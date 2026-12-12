use std::ops::ControlFlow;

use kickmix::{Angle, Circuit};
use kickmix_fuzz::{
    Batch, CircuitSummary, Element, FailedShot, FuzzError, FuzzOptions, FuzzReport, Layout,
    OperationCount, Outcome, Plan, Progress, RegisterInfo, Setup, Status, Totals, Verdict,
    Verifier, VerifierError, conclude, fuzz,
};

/// The 3-qubit increment from upstream's `kickmix_format.md`.
const INCREMENT: &str = "\
APPEND_TO_REGISTER q0 r0
APPEND_TO_REGISTER q1 r0
APPEND_TO_REGISTER q2 r0
REGISTER r0 \"target\"
CCX q0 q1 q2
CX q0 q1
X q0
";
/// Its inverse.
const DECREMENT: &str = "\
APPEND_TO_REGISTER q0 r0
APPEND_TO_REGISTER q1 r0
APPEND_TO_REGISTER q2 r0
REGISTER r0 \"target\"
X q0
CX q0 q1
CCX q0 q1 q2
";
const INCREMENT_HMR: &str = include_str!("data/increment_hmr.kmx");
const GF_MUL: &str = include_str!("data/gf_mul_8.kmx");
/// The field modulus recorded in `gf_mul_8.kmx`.
const GF_MODULUS: u64 = 0x11d;

/// Writes whole shots, laid out as `layout` says, register by register.
fn write_shots(
    batch: &mut dyn Batch,
    layout: &Layout,
    registers: usize,
    inputs: &[u64],
) -> Result<(), VerifierError> {
    let words = layout.words_per_shot();
    for register in 0..registers {
        let range = layout.register_words(register);
        let values: Vec<u64> = (inputs.chunks_exact(words))
            .flat_map(|shot| &shot[range.clone()])
            .copied()
            .collect();
        batch.write(register, &values)?;
    }
    Ok(())
}

/// Reads whole shots back, laid out as `layout` says.
fn read_shots(
    batch: &mut dyn Batch,
    layout: &Layout,
    registers: usize,
    shots: usize,
) -> Result<Vec<u64>, VerifierError> {
    let words = layout.words_per_shot();
    let mut outputs = vec![0; shots * words];
    for register in 0..registers {
        let range = layout.register_words(register);
        let values = batch.read(register)?;
        for (shot, value) in values.chunks_exact(range.len()).enumerate() {
            outputs[shot * words..][range.clone()].copy_from_slice(value);
        }
    }
    Ok(outputs)
}

/// Passes when no shot failed and the tally counted every shot.
fn by_failures(tally: &str, totals: &Totals) -> Result<Verdict, VerifierError> {
    let checked: u64 = tally.parse()?;
    let passed = totals.failed_shots == 0 && checked == totals.shots;
    Ok(Verdict {
        status: if passed {
            Status::Passed
        } else {
            Status::Failed
        },
        score: None,
        message: None,
        summary: tally.to_owned(),
    })
}

/// A verifier given shot by shot: `sample` fills one shot's words from its
/// number, circuit 0 runs, `check` says whether the shot passed. It fails a
/// shot with the reason `shot <n>`, and tallies the shots it checked.
struct PerShot<S, C> {
    layout: Layout,
    registers: usize,
    plan: Plan,
    checked: u64,
    sample: S,
    check: C,
}

fn per_shot<S, C>(sample: S, check: C) -> PerShot<S, C>
where
    S: FnMut(u64, &mut [u64]),
    C: FnMut(&[u64], &[u64], Angle) -> bool,
{
    PerShot {
        layout: Layout::new(&[]),
        registers: 0,
        plan: Plan::default(),
        checked: 0,
        sample,
        check,
    }
}

impl<S, C> Verifier for PerShot<S, C>
where
    S: FnMut(u64, &mut [u64]),
    C: FnMut(&[u64], &[u64], Angle) -> bool,
{
    fn configure(
        &mut self,
        circuits: &[CircuitSummary],
        _data: Option<&[u8]>,
        _params: &str,
        _seed: &[u8; 32],
    ) -> Result<Setup, VerifierError> {
        self.layout = Layout::new(&circuits[0].registers);
        self.registers = circuits[0].registers.len();
        Ok(Setup::Accepted(self.plan))
    }

    fn check(
        &mut self,
        batch: &mut dyn Batch,
        first_shot: u64,
        shots: usize,
    ) -> Result<Outcome, VerifierError> {
        let words = self.layout.words_per_shot();
        let mut inputs = vec![0; shots * words];
        for (shot, inputs) in (first_shot..).zip(inputs.chunks_exact_mut(words)) {
            (self.sample)(shot, inputs);
        }
        write_shots(batch, &self.layout, self.registers, &inputs)?;
        batch.apply(0)?;
        let outputs = read_shots(batch, &self.layout, self.registers, shots)?;
        let phases = batch.phases()?;
        assert_eq!(phases.len(), shots);

        let mut outcome = Outcome::default();
        for shot in 0..shots {
            let passed = (self.check)(
                &inputs[shot * words..][..words],
                &outputs[shot * words..][..words],
                Angle::from_bits(phases[shot]),
            );
            if !passed {
                outcome.failed[shot / 64] |= 1 << (shot % 64);
                (outcome.reasons).push(format!("shot {}", first_shot + shot as u64));
            }
        }
        self.checked += shots as u64;
        Ok(outcome)
    }

    fn tally(&mut self) -> Result<String, VerifierError> {
        Ok(self.checked.to_string())
    }

    fn merge(&mut self, earlier: &str, later: &str) -> Result<String, VerifierError> {
        Ok((earlier.parse::<u64>()? + later.parse::<u64>()?).to_string())
    }

    fn conclude(&mut self, tally: &str, totals: &Totals) -> Result<Verdict, VerifierError> {
        by_failures(tally, totals)
    }
}

/// A verifier that drives each batch with `check` itself.
struct Drives<F> {
    plan: Plan,
    checked: u64,
    check: F,
}

fn drives<F>(plan: Plan, check: F) -> Drives<F>
where
    F: FnMut(&mut dyn Batch, u64, usize) -> Result<Outcome, VerifierError>,
{
    Drives {
        plan,
        checked: 0,
        check,
    }
}

impl<F> Verifier for Drives<F>
where
    F: FnMut(&mut dyn Batch, u64, usize) -> Result<Outcome, VerifierError>,
{
    fn configure(
        &mut self,
        _: &[CircuitSummary],
        _: Option<&[u8]>,
        _: &str,
        _: &[u8; 32],
    ) -> Result<Setup, VerifierError> {
        Ok(Setup::Accepted(self.plan))
    }

    fn check(
        &mut self,
        batch: &mut dyn Batch,
        first_shot: u64,
        shots: usize,
    ) -> Result<Outcome, VerifierError> {
        self.checked += shots as u64;
        (self.check)(batch, first_shot, shots)
    }

    fn tally(&mut self) -> Result<String, VerifierError> {
        Ok(self.checked.to_string())
    }

    fn merge(&mut self, earlier: &str, later: &str) -> Result<String, VerifierError> {
        Ok((earlier.parse::<u64>()? + later.parse::<u64>()?).to_string())
    }

    fn conclude(&mut self, tally: &str, totals: &Totals) -> Result<Verdict, VerifierError> {
        by_failures(tally, totals)
    }
}

/// Expects a register of `bits` bits to come out one higher, with no phase.
fn increments(bits: u32) -> impl Verifier {
    per_shot(
        move |shot, inputs| inputs[0] = shot % (1 << bits),
        move |inputs, outputs, phase| {
            outputs[0] == (inputs[0] + 1) % (1 << bits) && phase == Angle::ZERO
        },
    )
}

/// As `increments(8)`, and also fails every input that is a multiple of 5.
fn picky_increments() -> impl Verifier {
    per_shot(
        |shot, inputs| inputs[0] = shot % 256,
        |inputs, outputs, phase| {
            outputs[0] == (inputs[0] + 1) % 256 && phase == Angle::ZERO && inputs[0] % 5 != 0
        },
    )
}

fn circuit(kmx: &str) -> Circuit {
    Circuit::from_kmx(kmx).unwrap()
}

fn options(shots: u64) -> FuzzOptions {
    FuzzOptions {
        shots: Some(shots),
        ..FuzzOptions::default()
    }
}

fn run(
    kmx: &str,
    verifier: &mut dyn Verifier,
    options: &FuzzOptions,
) -> Result<FuzzReport, FuzzError> {
    run_all(&[kmx], verifier, options)
}

fn run_all(
    kmx: &[&str],
    verifier: &mut dyn Verifier,
    options: &FuzzOptions,
) -> Result<FuzzReport, FuzzError> {
    let circuits: Vec<Circuit> = kmx.iter().map(|kmx| circuit(kmx)).collect();
    fuzz(&circuits, verifier, options, &mut |_| {
        ControlFlow::Continue(())
    })
}

#[test]
fn passes_a_correct_circuit() {
    let report = run(INCREMENT, &mut increments(3), &options(4096)).unwrap();
    assert_eq!(
        report,
        FuzzReport {
            shots: 4096,
            tally: "4096".to_owned(),
            ..FuzzReport::default()
        }
    );
}

#[test]
fn reports_failures_and_stops_past_the_limit() {
    let broken = INCREMENT.strip_suffix("X q0\n").unwrap();

    let options = FuzzOptions {
        max_reported: 2,
        ..options(4096)
    };
    let report = run(broken, &mut increments(3), &options).unwrap();
    assert_eq!(report.shots, 4096);
    assert_eq!(report.failed_shots, 4096);
    assert_eq!(report.verifier_failures, 4096);
    assert_eq!(report.scratch_failures, 0);
    assert!(!report.stopped_early);
    let failure = |shot: u64, input, output| FailedShot {
        shot,
        before: vec![input],
        after: vec![output],
        phase: Angle::ZERO,
        by_verifier: true,
        scratch_not_zero: false,
        reason: Some(format!("shot {shot}")),
    };
    assert_eq!(report.failures, [failure(0, 0, 0), failure(1, 1, 3)]);

    let options = FuzzOptions {
        max_failures: Some(0),
        ..options
    };
    let report = run(broken, &mut increments(3), &options).unwrap();
    assert_eq!(report.shots, 256);
    assert_eq!(report.failed_shots, 256);
    assert!(report.stopped_early);
    assert_eq!(report.failures[0], failure(0, 0, 0));
    assert_eq!(report.tally, "256");
}

#[test]
fn fails_shots_that_leave_scratch_dirty() {
    let dirty = format!("{INCREMENT}X q5\n");
    let options = FuzzOptions {
        max_reported: 1,
        ..options(600)
    };
    let report = run(&dirty, &mut increments(3), &options).unwrap();
    assert_eq!(report.shots, 600);
    assert_eq!(report.scratch_failures, 600);
    assert_eq!(report.verifier_failures, 0);
    assert_eq!(report.failed_shots, 600);
    assert!(report.failures[0].scratch_not_zero);
    assert!(!report.failures[0].by_verifier);
    assert_eq!(report.failures[0].reason, None);
}

#[test]
fn passes_phases_to_the_verifier() {
    let phased = "APPEND_TO_REGISTER q0 r0\nZ q0";
    let options = FuzzOptions {
        max_reported: 512,
        ..options(512)
    };
    let sample = |shot, inputs: &mut [u64]| inputs[0] = shot % 2;

    let mut half_turn_on_odd = per_shot(sample, |inputs, outputs, phase| {
        let expected = if inputs[0] == 1 {
            Angle::HALF_TURN
        } else {
            Angle::ZERO
        };
        outputs == inputs && phase == expected
    });
    let report = run(phased, &mut half_turn_on_odd, &options).unwrap();
    assert_eq!(report.failed_shots, 0);

    let mut no_phase = per_shot(sample, |inputs, outputs, phase| {
        outputs == inputs && phase == Angle::ZERO
    });
    let report = run(phased, &mut no_phase, &options).unwrap();
    assert_eq!(report.failed_shots, 256);
    assert_eq!(report.failures.len(), 256);
    for failure in &report.failures {
        assert_eq!(failure.before, [1]);
        assert_eq!(failure.phase, Angle::HALF_TURN);
    }
}

#[test]
fn round_trips_a_register_wider_than_a_word() {
    let mut wide: String = (0..70)
        .map(|q| format!("APPEND_TO_REGISTER q{q} r0\n"))
        .collect();
    wide.push_str("X q69\n");
    let mut verifier = per_shot(
        |shot, inputs| {
            inputs[0] = shot.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            inputs[1] = shot % 64;
        },
        |inputs, outputs, _| outputs[0] == inputs[0] && outputs[1] == inputs[1] ^ 32,
    );
    let report = run(&wide, &mut verifier, &options(512)).unwrap();
    assert_eq!(report.shots, 512);
    assert_eq!(report.failed_shots, 0);
}

#[test]
fn split_runs_merge_to_the_whole() {
    let range = |first_shot, shots| {
        let options = FuzzOptions {
            seed: [7; 32],
            first_shot,
            count_operations: true,
            max_reported: 4,
            ..options(shots)
        };
        run(INCREMENT_HMR, &mut picky_increments(), &options).unwrap()
    };
    let verdict = |reports: &[&FuzzReport]| {
        let mut totals = Totals::default();
        let mut tallies = Vec::new();
        for (index, report) in reports.iter().enumerate() {
            if index == 0 {
                totals = report.totals();
            } else {
                totals.add(&report.totals());
            }
            tallies.push(report.tally.as_str());
        }
        let circuits = [circuit(INCREMENT_HMR)];
        let mut fresh = picky_increments();
        let verdict =
            conclude(&circuits, &mut fresh, None, "", &[7; 32], &tallies, &totals).unwrap();
        (totals, verdict)
    };

    let whole = range(0, 1300);
    for split in [256, 512, 1024] {
        let (first, second) = (range(0, split), range(split, 1300 - split));
        let (totals, merged) = verdict(&[&first, &second]);
        assert_eq!(totals, whole.totals(), "split at {split}");
        assert_eq!(merged, verdict(&[&whole]).1, "split at {split}");
        let failures = (first.failures.iter()).chain(&second.failures).take(4);
        assert!(failures.eq(&whole.failures), "split at {split}");
    }

    // 52 of every 256 inputs are multiples of 5, and 4 of the last 20.
    assert_eq!(whole.failed_shots, 5 * 52 + 4);
    assert_eq!(whole.scratch_failures, 0);
    let executed = whole.totals().executed.unwrap();
    assert_eq!(executed.count("CCX"), 6 * 1300);
    // Each of the 5 conditional `CZ`s runs on the shots whose measurement
    // came up 1.
    let conditional = executed.conditional("CZ");
    assert!(0 < conditional && conditional < 5 * 1300, "{conditional}");
    assert_eq!(verdict(&[&whole]).1.status, Status::Failed);
}

#[test]
fn the_same_options_give_the_same_report() {
    let seeded = |seed| {
        let options = FuzzOptions {
            seed: [seed; 32],
            count_operations: true,
            max_reported: 4,
            ..options(1024)
        };
        run(INCREMENT_HMR, &mut picky_increments(), &options).unwrap()
    };
    assert_eq!(seeded(7), seeded(7));
    assert_ne!(seeded(7).executed, seeded(8).executed);
}

#[test]
fn a_rejected_circuit_does_not_run() {
    struct Refuses;
    impl Verifier for Refuses {
        fn configure(
            &mut self,
            circuits: &[CircuitSummary],
            data: Option<&[u8]>,
            params: &str,
            _: &[u8; 32],
        ) -> Result<Setup, VerifierError> {
            Ok(Setup::Rejected(format!(
                "{} registers, data {data:?}, params {params}",
                circuits[0].registers.len()
            )))
        }
        fn check(&mut self, _: &mut dyn Batch, _: u64, _: usize) -> Result<Outcome, VerifierError> {
            unreachable!()
        }
        fn tally(&mut self) -> Result<String, VerifierError> {
            unreachable!()
        }
        fn merge(&mut self, _: &str, _: &str) -> Result<String, VerifierError> {
            unreachable!()
        }
        fn conclude(&mut self, _: &str, _: &Totals) -> Result<Verdict, VerifierError> {
            unreachable!()
        }
    }
    let options = FuzzOptions {
        data: Some(vec![1, 2]),
        params: "abc".to_owned(),
        ..options(4096)
    };
    let report = run(INCREMENT, &mut Refuses, &options).unwrap();
    assert_eq!(
        report,
        FuzzReport {
            rejected: Some("1 registers, data Some([1, 2]), params abc".to_owned()),
            ..FuzzReport::default()
        }
    );
}

#[test]
fn tells_the_verifier_what_the_circuits_are() {
    struct Records(Vec<CircuitSummary>, [u8; 32]);
    impl Verifier for Records {
        fn configure(
            &mut self,
            circuits: &[CircuitSummary],
            _: Option<&[u8]>,
            _: &str,
            seed: &[u8; 32],
        ) -> Result<Setup, VerifierError> {
            *self = Records(circuits.to_vec(), *seed);
            Ok(Setup::Rejected(String::new()))
        }
        fn check(&mut self, _: &mut dyn Batch, _: u64, _: usize) -> Result<Outcome, VerifierError> {
            unreachable!()
        }
        fn tally(&mut self) -> Result<String, VerifierError> {
            unreachable!()
        }
        fn merge(&mut self, _: &str, _: &str) -> Result<String, VerifierError> {
            unreachable!()
        }
        fn conclude(&mut self, _: &str, _: &Totals) -> Result<Verdict, VerifierError> {
            unreachable!()
        }
    }
    let kmx = "APPEND_TO_REGISTER q0 r0
               REGISTER r0 \"named\"
               APPEND_TO_REGISTER b0 r1
               APPEND_TO_REGISTER q1 r1
               CCX q0 q1 q2
               CCX q0 q1 q2 if b0
               Z_POW q0 0.25
               Z_POW q0 0.125
               Z_POW q0 0.0625 if b0
               PUSH_CONDITION if b0
               X q1
               POP_CONDITION";
    let mut verifier = Records(Vec::new(), [0; 32]);
    let options = FuzzOptions {
        seed: [9; 32],
        ..options(1)
    };
    run_all(&[kmx, INCREMENT], &mut verifier, &options).unwrap();
    let Records(summaries, seed) = verifier;
    assert_eq!(seed, [9; 32]);
    assert_eq!(summaries.len(), 2);

    let summary = &summaries[0];
    // Unnamed registers are named by index.
    let register = |name: &str, elements: &[Element]| RegisterInfo {
        name: name.to_owned(),
        elements: elements.to_vec(),
    };
    assert_eq!(
        summary.registers,
        [
            register("named", &[Element::Qubit(0)]),
            register("r1", &[Element::Bit(0), Element::Qubit(1)]),
        ]
    );
    assert!(summary.registers[0].holds_qubits());
    assert!(!summary.registers[1].holds_qubits() && !summary.registers[1].holds_bits());
    assert_eq!((summary.num_qubits, summary.num_bits), (3, 1));

    let operations = &summary.operations;
    let count = |name: &str, count, conditional| OperationCount {
        name: name.to_owned(),
        count,
        conditional,
    };
    // By name, the conditional forms in their own: `PUSH_CONDITION` is not a
    // conditional `POP_CONDITION`.
    assert_eq!(
        operations.operations,
        [
            count("CCX", 2, 1),
            count("POP_CONDITION", 1, 0),
            count("PUSH_CONDITION", 1, 0),
            count("X", 1, 0),
            count("Z_POW", 3, 1),
        ]
    );
    assert_eq!(operations.num_toffoli_like(), 2);
    // A quarter of a half turn is a T, an eighth and a sixteenth are not.
    assert_eq!(operations.z_pow_levels, [0, 0, 0, 1, 1, 1]);
    assert_eq!(operations.num_t_like(), 1);
    assert_eq!(operations.num_z_pow(4..), 2);

    assert_eq!(
        summaries[1].registers,
        [register("target", &[0, 1, 2].map(Element::Qubit))]
    );
    assert_eq!(summaries[1].operations.count("CX"), 1);
}

/// Applies the increment, writes what it read back after clearing, and
/// applies the decrement: shot `n` must go from `n % 8` up by one and back.
fn round_trip(plan: Plan) -> impl Verifier {
    drives(plan, |batch, first_shot, shots| {
        // What is written before a clear is not what the shot started from.
        batch.write(0, &vec![5; shots])?;
        batch.clear()?;
        let x: Vec<u64> = (first_shot..).take(shots).map(|shot| shot % 8).collect();
        batch.write(0, &x)?;
        batch.apply(0)?;
        let up = batch.read(0)?;
        batch.clear()?;
        batch.write(0, &up)?;
        batch.apply(1)?;
        let down = batch.read(0)?;

        let mut outcome = Outcome::default();
        for shot in 0..shots {
            if up[shot] != (x[shot] + 1) % 8 || down[shot] != x[shot] {
                outcome.failed[shot / 64] |= 1 << (shot % 64);
            }
        }
        Ok(outcome)
    })
}

#[test]
fn runs_a_family_of_circuits_on_the_same_shots() {
    let plan = Plan {
        shots: Some(1000),
        count_executed: true,
    };
    let options = FuzzOptions {
        shots: None,
        max_reported: 1,
        ..FuzzOptions::default()
    };

    let report = run_all(&[INCREMENT, DECREMENT], &mut round_trip(plan), &options).unwrap();
    assert_eq!(report.plan, plan);
    assert_eq!(report.shots, 1000);
    assert_eq!(report.failed_shots, 0);
    let executed = report.totals().executed.unwrap();
    assert_eq!(executed.count("CCX"), 2 * 1000);

    // The scratch qubit of the second circuit is past the first's qubits.
    let dirty = format!("{DECREMENT}X q5\n");
    let report = run_all(&[INCREMENT, &dirty], &mut round_trip(plan), &options).unwrap();
    assert_eq!(report.scratch_failures, 1000);
    assert_eq!(report.verifier_failures, 0);

    let broken = DECREMENT.strip_suffix("CCX q0 q1 q2\n").unwrap();
    let report = run_all(&[INCREMENT, broken], &mut round_trip(plan), &options).unwrap();
    // Without its carry, 3 → 4 comes back as 7, and 7 → 0 as 3.
    assert_eq!(report.verifier_failures, 250);
    let failure = &report.failures[0];
    assert_eq!(
        (failure.shot, &failure.before[..], &failure.after[..]),
        (3, &[3][..], &[7][..])
    );
}

#[test]
fn a_run_follows_the_plan() {
    let plan = Plan {
        shots: Some(1000),
        count_executed: false,
    };
    let run = |shots, first_shot| {
        let options = FuzzOptions {
            shots,
            first_shot,
            ..FuzzOptions::default()
        };
        run_all(&[INCREMENT, DECREMENT], &mut round_trip(plan), &options)
    };
    assert_eq!(run(None, 512).unwrap().shots, 488);
    assert_eq!(run(Some(256), 512).unwrap().shots, 256);
    let report = run(Some(5000), 0).unwrap();
    assert_eq!(report.shots, 1000);
    assert!(!report.stopped_early);
    assert_eq!(report.executed, None);

    let error = run(None, 1024).unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid options: the verifier plans 1000 shots, and the run starts at shot 1024"
    );
    let unplanned = run_all(&[INCREMENT], &mut increments(3), &FuzzOptions::default());
    assert!(matches!(unplanned, Err(FuzzError::Options(_))));
}

#[test]
fn a_misused_batch_fails_the_run() {
    let misuse = |check: &dyn Fn(&mut dyn Batch, usize) -> Result<Outcome, VerifierError>| {
        let mut verifier = drives(Plan::default(), |batch, _, shots| check(batch, shots));
        let error = run(INCREMENT, &mut verifier, &options(300)).unwrap_err();
        assert!(matches!(error, FuzzError::Verifier(_)), "{error}");
        error.to_string()
    };
    assert_eq!(
        misuse(&|batch, _| batch.read(1).map(|_| Outcome::default())),
        "the verifier failed: there is no register 1: there are 1"
    );
    assert_eq!(
        misuse(&|batch, _| batch.apply(2).map(|_| Outcome::default())),
        "the verifier failed: there is no circuit 2: there are 1"
    );
    assert_eq!(
        misuse(&|batch, _| batch.write(0, &[0; 3]).map(|_| Outcome::default())),
        "the verifier failed: 3 words were written to register 0, which takes 1 in each of 256 \
         shots"
    );
    assert_eq!(
        misuse(&|batch, shots| batch.write(0, &vec![8; shots]).map(|_| Outcome::default())),
        "the verifier failed: a bit above the 3 of register 0 was written"
    );
    // The first misuse ends the run, whatever the verifier makes of it.
    assert_eq!(
        misuse(&|batch, _| {
            let _ = batch.apply(7);
            batch.apply(0)?;
            Ok(Outcome::default())
        }),
        "the verifier failed: there is no circuit 7: there are 1"
    );
    assert_eq!(
        misuse(&|_, _| Ok(Outcome::default())),
        "the verifier failed: `check` applied no circuit"
    );
    assert_eq!(
        misuse(&|batch, _| {
            batch.apply(0)?;
            Ok(Outcome {
                failed: [0, 1 << 50, 0, 0],
                reasons: Vec::new(),
            })
        }),
        "the verifier failed: `check` failed shots past the 44 of its batch"
    );
}

#[test]
fn tells_errors_apart() {
    let overlapping = "APPEND_TO_REGISTER q0 r0\nAPPEND_TO_REGISTER q0 r1";
    let error = run(overlapping, &mut increments(1), &options(256)).unwrap_err();
    assert!(matches!(error, FuzzError::Circuit(_)), "{error}");
    let error = run_all(&[INCREMENT, overlapping], &mut increments(1), &options(256));
    assert_eq!(
        error.unwrap_err().to_string(),
        "the circuit can't be fuzzed: circuit 1: q0 appears more than once in the registers"
    );
    let error = run_all(&[], &mut increments(1), &options(256)).unwrap_err();
    assert!(matches!(error, FuzzError::Options(_)), "{error}");

    let misaligned = FuzzOptions {
        first_shot: 100,
        ..options(256)
    };
    let error = run(INCREMENT, &mut increments(3), &misaligned).unwrap_err();
    assert!(matches!(error, FuzzError::Options(_)), "{error}");
    let overflowing = FuzzOptions {
        first_shot: u64::MAX - 255,
        ..options(257)
    };
    let error = run(INCREMENT, &mut increments(3), &overflowing).unwrap_err();
    assert!(matches!(error, FuzzError::Options(_)), "{error}");

    let mut fails = drives(Plan::default(), |_, _, _| Err("no inputs today".into()));
    let error = run(INCREMENT, &mut fails, &options(256)).unwrap_err();
    assert!(matches!(error, FuzzError::Verifier(_)), "{error}");
    assert_eq!(error.to_string(), "the verifier failed: no inputs today");
}

#[test]
fn concluding_needs_a_tally_and_a_finite_score() {
    struct Scores(f64);
    impl Verifier for Scores {
        fn configure(
            &mut self,
            _: &[CircuitSummary],
            _: Option<&[u8]>,
            _: &str,
            _: &[u8; 32],
        ) -> Result<Setup, VerifierError> {
            Ok(Setup::Accepted(Plan::default()))
        }
        fn check(&mut self, _: &mut dyn Batch, _: u64, _: usize) -> Result<Outcome, VerifierError> {
            unreachable!()
        }
        fn tally(&mut self) -> Result<String, VerifierError> {
            unreachable!()
        }
        fn merge(&mut self, earlier: &str, later: &str) -> Result<String, VerifierError> {
            Ok(format!("{earlier}{later}"))
        }
        fn conclude(&mut self, tally: &str, _: &Totals) -> Result<Verdict, VerifierError> {
            Ok(Verdict {
                status: Status::Passed,
                score: Some(self.0),
                message: None,
                summary: tally.to_owned(),
            })
        }
    }
    let circuits = [circuit(INCREMENT)];
    let totals = Totals::default();
    let concluded = |score, tallies: &[&str]| {
        conclude(
            &circuits,
            &mut Scores(score),
            None,
            "",
            &[0; 32],
            tallies,
            &totals,
        )
    };
    assert_eq!(concluded(1.5, &["1", "2", "3"]).unwrap().summary, "123");
    let error = concluded(f64::NAN, &["1"]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the verifier failed: its score, NaN, is not a finite number"
    );
    assert!(matches!(concluded(1.5, &[]), Err(FuzzError::Options(_))));
}

#[test]
fn reports_progress_and_stops_on_break() {
    let mut seen = Vec::new();
    let report = fuzz(
        &[circuit(INCREMENT)],
        &mut increments(3),
        &options(1000),
        &mut |progress| {
            seen.push((progress.shots, progress.failed_shots, progress.total_shots));
            if progress.shots < 512 {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        },
    )
    .unwrap();
    assert_eq!(seen, [(256, 0, 1000), (512, 0, 1000)]);
    assert_eq!(report.shots, 512);
    assert!(report.stopped_early);

    // A run asked for more shots than the plan sets out to run the plan.
    let plan = Plan {
        shots: Some(1000),
        count_executed: false,
    };
    let mut seen = Vec::new();
    let circuits = [circuit(INCREMENT), circuit(DECREMENT)];
    let mut said = |progress: &Progress| {
        seen.push((progress.shots, progress.total_shots));
        ControlFlow::Continue(())
    };
    fuzz(&circuits, &mut round_trip(plan), &options(5000), &mut said).unwrap();
    assert_eq!(seen.last(), Some(&(1000, 1000)));
}

/// Carry-less multiplication modulo `GF_MODULUS`: bit `k` is the coefficient of `x^k`.
fn gf_mul(mut a: u64, b: u64) -> u64 {
    let mut product = 0;
    for i in 0..8 {
        if b >> i & 1 == 1 {
            product ^= a;
        }
        a <<= 1;
        if a & 0x100 != 0 {
            a ^= GF_MODULUS;
        }
    }
    product
}

/// SplitMix64's output function.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// The `gf_mul` task for GF(2^8): registers `A`, `B` and `C` of 8 bits; on
/// every shot `C ^= A·B`, `A` and `B` restored, no phase. Every `(A, B)` pair
/// comes up once in 65,536 shots; `C` is drawn from the seed and the shot.
fn gf_mul_task() -> impl Verifier {
    struct GfMul {
        seed: u64,
        registers: [usize; 3],
        checked: u64,
    }
    impl Verifier for GfMul {
        fn configure(
            &mut self,
            circuits: &[CircuitSummary],
            _: Option<&[u8]>,
            _: &str,
            seed: &[u8; 32],
        ) -> Result<Setup, VerifierError> {
            let registers = &circuits[0].registers;
            let index_of = |name| {
                registers
                    .iter()
                    .position(|register| register.name == name && register.bits() == 8)
            };
            let (Some(a), Some(b), Some(c), 3) =
                (index_of("A"), index_of("B"), index_of("C"), registers.len())
            else {
                return Ok(Setup::Rejected(
                    "registers must be exactly A, B, C of 8 bits".to_owned(),
                ));
            };
            *self = GfMul {
                seed: u64::from_le_bytes(seed[..8].try_into()?),
                registers: [a, b, c],
                checked: 0,
            };
            Ok(Setup::Accepted(Plan {
                shots: Some(1 << 16),
                count_executed: true,
            }))
        }

        fn check(
            &mut self,
            batch: &mut dyn Batch,
            first_shot: u64,
            shots: usize,
        ) -> Result<Outcome, VerifierError> {
            let numbers = first_shot..first_shot + shots as u64;
            let a: Vec<u64> = numbers.clone().map(|shot| shot & 0xff).collect();
            let b: Vec<u64> = numbers.clone().map(|shot| shot >> 8 & 0xff).collect();
            let c: Vec<u64> = numbers.map(|shot| mix(self.seed ^ shot) & 0xff).collect();
            let [ra, rb, rc] = self.registers;
            batch.write(ra, &a)?;
            batch.write(rb, &b)?;
            batch.write(rc, &c)?;
            batch.apply(0)?;
            let (a_out, b_out, c_out) = (batch.read(ra)?, batch.read(rb)?, batch.read(rc)?);
            let phases = batch.phases()?;
            let mut outcome = Outcome::default();
            for shot in 0..shots {
                let restored = a_out[shot] == a[shot] && b_out[shot] == b[shot];
                let multiplied = c_out[shot] == c[shot] ^ gf_mul(a[shot], b[shot]);
                if !(restored && multiplied && phases[shot] == 0) {
                    outcome.failed[shot / 64] |= 1 << (shot % 64);
                }
            }
            self.checked += shots as u64;
            Ok(outcome)
        }

        fn tally(&mut self) -> Result<String, VerifierError> {
            Ok(self.checked.to_string())
        }

        fn merge(&mut self, earlier: &str, later: &str) -> Result<String, VerifierError> {
            Ok((earlier.parse::<u64>()? + later.parse::<u64>()?).to_string())
        }

        fn conclude(&mut self, tally: &str, totals: &Totals) -> Result<Verdict, VerifierError> {
            let toffolis = totals
                .executed
                .as_ref()
                .map(|executed| executed.num_toffoli_like());
            Ok(Verdict {
                score: toffolis.map(|toffolis| toffolis as f64 / totals.shots as f64),
                ..by_failures(tally, totals)?
            })
        }
    }
    GfMul {
        seed: 0,
        registers: [0; 3],
        checked: 0,
    }
}

#[test]
fn multiplies_in_the_recorded_field() {
    assert_eq!(gf_mul(0x57, 1), 0x57);
    // x^7 · x = x^8 = x^4 + x^3 + x^2 + 1.
    assert_eq!(gf_mul(0x80, 2), 0x1d);
    assert_eq!(gf_mul(2, 0x80), 0x1d);
}

/// The multiplier was generated by the Python package, so this checks the loop
/// against a circuit it had no part in.
#[test]
fn verifies_the_python_packages_multiplier() {
    let options = FuzzOptions {
        seed: [3; 32],
        ..FuzzOptions::default()
    };
    let checked = |kmx: &str| {
        let report = run(kmx, &mut gf_mul_task(), &options).unwrap();
        let circuits = [circuit(kmx)];
        let tallies = [report.tally.as_str()];
        let totals = report.totals();
        let verdict = conclude(
            &circuits,
            &mut gf_mul_task(),
            None,
            "",
            &[3; 32],
            &tallies,
            &totals,
        );
        (report, verdict.unwrap())
    };
    let (report, verdict) = checked(GF_MUL);
    assert_eq!(report.rejected, None);
    assert_eq!(report.shots, 1 << 16);
    assert_eq!(report.failed_shots, 0);
    assert_eq!(
        (verdict.status, verdict.score),
        (Status::Passed, Some(27.0))
    );

    let position = GF_MUL.find("CCX ").unwrap();
    let line_end = position + GF_MUL[position..].find('\n').unwrap() + 1;
    let broken = format!("{}{}", &GF_MUL[..position], &GF_MUL[line_end..]);
    let (report, verdict) = checked(&broken);
    assert_eq!(report.shots, 1 << 16);
    assert!(report.failed_shots > 0);
    assert_eq!(
        (verdict.status, verdict.score),
        (Status::Failed, Some(26.0))
    );
}

#[test]
fn the_multiplier_task_rejects_other_registers() {
    let report = run(INCREMENT, &mut gf_mul_task(), &options(256)).unwrap();
    assert!(report.rejected.is_some());
    assert_eq!(report.shots, 0);
}
