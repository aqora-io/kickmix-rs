use std::ops::ControlFlow;

use kickmix::{Angle, Circuit, OpKind};
use kickmix_fuzz::{
    CircuitSummary, FailedShot, FuzzError, FuzzOptions, FuzzReport, Layout, RegisterInfo, Setup,
    Verifier, VerifierError, fuzz,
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
const INCREMENT_HMR: &str = include_str!("data/increment_hmr.kmx");
const GF_MUL: &str = include_str!("data/gf_mul_8.kmx");
/// The field modulus recorded in `gf_mul_8.kmx`.
const GF_MODULUS: u64 = 0x11d;

/// A verifier given shot by shot: `sample` fills one shot's words from its
/// number, `check` says whether one shot passes.
struct PerShot<S, C> {
    layout: Layout,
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
        circuit: &CircuitSummary,
        _params: &str,
    ) -> Result<Setup, VerifierError> {
        self.layout = Layout::new(&circuit.registers);
        Ok(Setup::Accepted)
    }

    fn sample(
        &mut self,
        _seed: &[u8; 32],
        first_shot: u64,
        shots: usize,
        inputs: &mut [u64],
    ) -> Result<(), VerifierError> {
        let words = self.layout.words_per_shot();
        assert_eq!(inputs.len(), shots * words);
        assert!(inputs.iter().all(|&word| word == 0));
        for (shot, inputs) in (first_shot..).zip(inputs.chunks_exact_mut(words)) {
            (self.sample)(shot, inputs);
        }
        Ok(())
    }

    fn check(
        &mut self,
        shots: usize,
        inputs: &[u64],
        outputs: &[u64],
        phases: &[u64],
        failed: &mut [u64; 4],
    ) -> Result<(), VerifierError> {
        let words = self.layout.words_per_shot();
        assert_eq!(inputs.len(), shots * words);
        assert_eq!(outputs.len(), shots * words);
        assert_eq!(phases.len(), shots * 2);
        assert_eq!(*failed, [0; 4]);
        for shot in 0..shots {
            let phase = Angle::from_bits(
                u128::from(phases[shot * 2 + 1]) << 64 | u128::from(phases[shot * 2]),
            );
            let passed = (self.check)(
                &inputs[shot * words..][..words],
                &outputs[shot * words..][..words],
                phase,
            );
            if !passed {
                failed[shot / 64] |= 1 << (shot % 64);
            }
        }
        Ok(())
    }
}

/// Expects a register of `bits` bits to come out one higher, with no phase.
fn increments(bits: u32) -> impl Verifier {
    per_shot(
        |shot, inputs| inputs[0] = shot,
        move |inputs, outputs, phase| {
            outputs[0] == (inputs[0] + 1) % (1 << bits) && phase == Angle::ZERO
        },
    )
}

/// As `increments(8)`, and also fails every input that is a multiple of 5.
fn picky_increments() -> impl Verifier {
    per_shot(
        |shot, inputs| inputs[0] = shot,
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
        shots,
        ..FuzzOptions::default()
    }
}

fn run(
    kmx: &str,
    verifier: &mut dyn Verifier,
    options: &FuzzOptions,
) -> Result<FuzzReport, FuzzError> {
    fuzz(&circuit(kmx), verifier, options, &mut |_| {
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
    let failure = |shot, input, output| FailedShot {
        shot,
        inputs: vec![input],
        outputs: vec![output],
        phase: Angle::ZERO,
        by_verifier: true,
        scratch_not_zero: false,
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
        assert_eq!(failure.inputs, [1]);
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
fn clears_input_bits_above_the_width() {
    let mut verifier = per_shot(
        |_, inputs| inputs[0] = u64::MAX,
        |inputs, outputs, _| inputs == [7] && outputs == [0],
    );
    let report = run(INCREMENT, &mut verifier, &options(256)).unwrap();
    assert_eq!(report.failed_shots, 0);
}

#[test]
fn split_runs_add_up() {
    let range = |first_shot, shots| {
        let options = FuzzOptions {
            seed: [7; 32],
            first_shot,
            count_operations: true,
            ..options(shots)
        };
        run(INCREMENT_HMR, &mut picky_increments(), &options).unwrap()
    };
    let whole = range(0, 1024);
    let (first, second) = (range(0, 512), range(512, 512));

    assert_eq!(whole.shots, first.shots + second.shots);
    assert_eq!(whole.failed_shots, first.failed_shots + second.failed_shots);
    assert_eq!(
        whole.verifier_failures,
        first.verifier_failures + second.verifier_failures
    );
    assert_eq!(
        whole.scratch_failures,
        first.scratch_failures + second.scratch_failures
    );
    let executed = whole.executed.unwrap();
    let mut sum = first.executed.unwrap();
    sum += &second.executed.unwrap();
    assert_eq!(executed, sum);

    // 52 of every 256 inputs are multiples of 5.
    assert_eq!(whole.failed_shots, 4 * 52);
    assert_eq!(whole.scratch_failures, 0);
    assert_eq!(executed.count(OpKind::Ccx), 6 * 1024);
    // Each of the 5 conditional `CZ`s runs on the shots whose measurement came up 1.
    let conditional = executed.count(OpKind::CzIf);
    assert!(0 < conditional && conditional < 5 * 1024, "{conditional}");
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
            circuit: &CircuitSummary,
            params: &str,
        ) -> Result<Setup, VerifierError> {
            Ok(Setup::Rejected(format!(
                "{} registers, params {params}",
                circuit.registers.len()
            )))
        }
        fn sample(
            &mut self,
            _: &[u8; 32],
            _: u64,
            _: usize,
            _: &mut [u64],
        ) -> Result<(), VerifierError> {
            unreachable!()
        }
        fn check(
            &mut self,
            _: usize,
            _: &[u64],
            _: &[u64],
            _: &[u64],
            _: &mut [u64; 4],
        ) -> Result<(), VerifierError> {
            unreachable!()
        }
    }
    let options = FuzzOptions {
        params: "abc".to_owned(),
        ..options(4096)
    };
    let report = run(INCREMENT, &mut Refuses, &options).unwrap();
    assert_eq!(
        report,
        FuzzReport {
            rejected: Some("1 registers, params abc".to_owned()),
            ..FuzzReport::default()
        }
    );
}

#[test]
fn tells_the_verifier_what_the_circuit_is() {
    struct Records(CircuitSummary);
    impl Verifier for Records {
        fn configure(&mut self, circuit: &CircuitSummary, _: &str) -> Result<Setup, VerifierError> {
            self.0 = circuit.clone();
            Ok(Setup::Accepted)
        }
        fn sample(
            &mut self,
            _: &[u8; 32],
            _: u64,
            _: usize,
            _: &mut [u64],
        ) -> Result<(), VerifierError> {
            Ok(())
        }
        fn check(
            &mut self,
            _: usize,
            _: &[u64],
            _: &[u64],
            _: &[u64],
            _: &mut [u64; 4],
        ) -> Result<(), VerifierError> {
            Ok(())
        }
    }
    let kmx = "APPEND_TO_REGISTER q0 r0
               REGISTER r0 \"named\"
               APPEND_TO_REGISTER b0 r1
               APPEND_TO_REGISTER q1 r1
               CCX q0 q1 q2
               Z_POW q0 0.25
               Z_POW q0 0.125
               Z_POW q0 0.0625 if b0";
    let mut verifier = Records(CircuitSummary::default());
    run(kmx, &mut verifier, &options(1)).unwrap();
    let info = |name: &str, bits, qubits| RegisterInfo {
        name: name.to_owned(),
        bits,
        qubits: vec![qubits],
    };
    let summary = verifier.0;
    // Unnamed registers are named by index; element 1 of `r1` is its qubit.
    assert_eq!(
        summary.registers,
        [info("named", 1, 0b1), info("r1", 2, 0b10)]
    );
    assert_eq!((summary.num_qubits, summary.num_bits), (3, 1));
    let counts = ["CCX", "Z_POW", "Z_POW_IF", "CX"].map(|name| summary.count(name));
    assert_eq!(counts, [1, 2, 1, 0]);
    // The T angle is not a rotation; an eighth and a sixteenth of a turn are.
    assert_eq!(summary.rotations, 2);
}

#[test]
fn tells_errors_apart() {
    let overlapping = "APPEND_TO_REGISTER q0 r0\nAPPEND_TO_REGISTER q0 r1";
    let error = run(overlapping, &mut increments(1), &options(256)).unwrap_err();
    assert!(matches!(error, FuzzError::Circuit(_)), "{error}");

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

    struct Fails;
    impl Verifier for Fails {
        fn configure(&mut self, _: &CircuitSummary, _: &str) -> Result<Setup, VerifierError> {
            Ok(Setup::Accepted)
        }
        fn sample(
            &mut self,
            _: &[u8; 32],
            _: u64,
            _: usize,
            _: &mut [u64],
        ) -> Result<(), VerifierError> {
            Err("no inputs today".into())
        }
        fn check(
            &mut self,
            _: usize,
            _: &[u64],
            _: &[u64],
            _: &[u64],
            _: &mut [u64; 4],
        ) -> Result<(), VerifierError> {
            unreachable!()
        }
    }
    let error = run(INCREMENT, &mut Fails, &options(256)).unwrap_err();
    assert!(matches!(error, FuzzError::Verifier(_)), "{error}");
    assert_eq!(error.to_string(), "the verifier failed: no inputs today");
}

#[test]
fn reports_progress_and_stops_on_break() {
    let mut seen = Vec::new();
    let report = fuzz(
        &circuit(INCREMENT),
        &mut increments(3),
        &options(1000),
        &mut |progress| {
            seen.push((progress.shots, progress.failed_shots));
            if progress.shots < 512 {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        },
    )
    .unwrap();
    assert_eq!(seen, [(256, 0), (512, 0)]);
    assert_eq!(report.shots, 512);
    assert!(report.stopped_early);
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
#[derive(Default)]
struct GfMul {
    words: usize,
    a: usize,
    b: usize,
    c: usize,
}

impl Verifier for GfMul {
    fn configure(
        &mut self,
        circuit: &CircuitSummary,
        _params: &str,
    ) -> Result<Setup, VerifierError> {
        let registers = &circuit.registers;
        let layout = Layout::new(registers);
        let word_of = |name| {
            let index = registers
                .iter()
                .position(|register| register.name == name && register.bits == 8)?;
            Some(layout.register_words(index).start)
        };
        let (Some(a), Some(b), Some(c), 3) =
            (word_of("A"), word_of("B"), word_of("C"), registers.len())
        else {
            return Ok(Setup::Rejected(
                "registers must be exactly A, B, C of 8 bits".to_owned(),
            ));
        };
        *self = Self {
            words: layout.words_per_shot(),
            a,
            b,
            c,
        };
        Ok(Setup::Accepted)
    }

    fn sample(
        &mut self,
        seed: &[u8; 32],
        first_shot: u64,
        _shots: usize,
        inputs: &mut [u64],
    ) -> Result<(), VerifierError> {
        let seed = u64::from_le_bytes(seed[..8].try_into()?);
        for (shot, inputs) in (first_shot..).zip(inputs.chunks_exact_mut(self.words)) {
            let pair = shot % (1 << 16);
            inputs[self.a] = pair & 0xff;
            inputs[self.b] = pair >> 8;
            inputs[self.c] = mix(seed ^ shot) & 0xff;
        }
        Ok(())
    }

    fn check(
        &mut self,
        shots: usize,
        inputs: &[u64],
        outputs: &[u64],
        phases: &[u64],
        failed: &mut [u64; 4],
    ) -> Result<(), VerifierError> {
        for shot in 0..shots {
            let inputs = &inputs[shot * self.words..][..self.words];
            let outputs = &outputs[shot * self.words..][..self.words];
            let (a, b, c) = (inputs[self.a], inputs[self.b], inputs[self.c]);
            let restored = outputs[self.a] == a && outputs[self.b] == b;
            let multiplied = outputs[self.c] == c ^ gf_mul(a, b);
            let no_phase = phases[shot * 2] == 0 && phases[shot * 2 + 1] == 0;
            if !(restored && multiplied && no_phase) {
                failed[shot / 64] |= 1 << (shot % 64);
            }
        }
        Ok(())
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
        count_operations: true,
        ..options(1 << 16)
    };
    let report = run(GF_MUL, &mut GfMul::default(), &options).unwrap();
    assert_eq!(report.rejected, None);
    assert_eq!(report.shots, 1 << 16);
    assert_eq!(report.failed_shots, 0);
    assert_eq!(report.executed.unwrap().num_toffoli_like(), 27 << 16);

    let position = GF_MUL.find("CCX ").unwrap();
    let line_end = position + GF_MUL[position..].find('\n').unwrap() + 1;
    let broken = format!("{}{}", &GF_MUL[..position], &GF_MUL[line_end..]);
    let report = run(&broken, &mut GfMul::default(), &options).unwrap();
    assert_eq!(report.shots, 1 << 16);
    assert!(report.failed_shots > 0);
    assert_eq!(report.executed.unwrap().num_toffoli_like(), 26 << 16);
}

#[test]
fn the_multiplier_task_rejects_other_registers() {
    let report = run(INCREMENT, &mut GfMul::default(), &options(256)).unwrap();
    assert!(report.rejected.is_some());
    assert_eq!(report.shots, 0);
}
