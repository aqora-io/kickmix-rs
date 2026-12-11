use kickmix::{
    Angle, B256, BitId, Circuit, OpKind, OpStats, QubitId, RegisterId, Simulator, build_info,
};

const SHOTS: usize = Simulator::BATCH_SIZE;
const TARGET: RegisterId = RegisterId(0);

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

/// A coin flip into `b0`, then a flip of `q1` on the shots where it came up 1.
const MEASURE_THEN_FLIP: &str = "HMR q0 b0\nX q1 if b0";

fn circuit(kmx: &str) -> Circuit {
    Circuit::from_kmx(kmx).unwrap()
}

fn increment_hmr() -> Circuit {
    circuit(include_str!("data/increment_hmr.kmx"))
}

fn ones(shots: [u64; 4]) -> u64 {
    shots.iter().map(|word| u64::from(word.count_ones())).sum()
}

/// Runs `circuit` once on a zeroed state and returns the simulator.
fn run(mut sim: Simulator, circuit: &Circuit) -> Simulator {
    sim.configure_for(circuit).unwrap();
    sim.apply(circuit).unwrap();
    sim
}

#[test]
fn increments_three_qubits() {
    let circuit = circuit(INCREMENT);
    let mut sim = Simulator::new(0);
    sim.configure_for(&circuit).unwrap();
    for shot in 0..SHOTS {
        sim.write_register(TARGET, shot, &[shot as u64 % 8])
            .unwrap();
    }
    sim.apply(&circuit).unwrap();
    for shot in 0..SHOTS {
        assert_eq!(
            sim.read_register(TARGET, shot).unwrap(),
            [(shot as u64 + 1) % 8]
        );
        assert_eq!(sim.phase(shot).unwrap(), Angle::ZERO);
    }
}

#[test]
fn increments_eight_qubits_with_measured_ancillas() {
    let circuit = increment_hmr();
    let mut sim = Simulator::new(7);
    sim.configure_for(&circuit).unwrap();
    for shot in 0..SHOTS {
        sim.write_register(TARGET, shot, &[shot as u64]).unwrap();
    }
    sim.apply(&circuit).unwrap();
    for shot in 0..SHOTS {
        assert_eq!(
            sim.read_register(TARGET, shot).unwrap(),
            [(shot as u64 + 1) % 256]
        );
        assert_eq!(sim.phase(shot).unwrap(), Angle::ZERO);
    }
    let ancillas: Vec<QubitId> = (12..=16).map(QubitId).collect();
    assert_eq!(sim.or_qubit_shots(&ancillas).unwrap(), [0; 4]);
}

#[test]
fn tracks_the_phase() {
    for (kmx, phase) in [
        ("Z q0", Angle::HALF_TURN),
        (
            "Z_POW q0 0.25",
            Angle::from_bits(Angle::HALF_TURN.to_bits() / 4),
        ),
    ] {
        let circuit = circuit(kmx);
        let mut sim = Simulator::new(0);
        sim.configure_for(&circuit).unwrap();
        sim.write_qubit(QubitId(0), 1, true).unwrap();
        sim.apply(&circuit).unwrap();
        assert_eq!(sim.phase(0).unwrap(), Angle::ZERO, "{kmx}");
        assert_eq!(sim.phase(1).unwrap(), phase, "{kmx}");
    }
}

#[test]
fn the_seed_fixes_the_measurements() {
    let circuit = circuit(MEASURE_THEN_FLIP);
    let outcomes = |seed| {
        run(Simulator::new(seed), &circuit)
            .bit_shots(BitId(0))
            .unwrap()
    };
    assert_eq!(outcomes(5), outcomes(5));
    assert_ne!(outcomes(5), outcomes(6));
}

#[test]
fn reseeding_equals_a_new_simulator() {
    let circuit = circuit(MEASURE_THEN_FLIP);
    let fresh = run(Simulator::new(5), &circuit)
        .bit_shots(BitId(0))
        .unwrap();

    let mut sim = run(Simulator::new(1), &circuit);
    assert_ne!(sim.bit_shots(BitId(0)).unwrap(), fresh);
    sim.reseed(5);
    sim.clear_for_shot();
    sim.apply(&circuit).unwrap();
    assert_eq!(sim.bit_shots(BitId(0)).unwrap(), fresh);
}

#[test]
fn rejects_bad_arguments() {
    let circuit = circuit(INCREMENT);
    let mut sim = Simulator::new(0);
    sim.configure_for(&circuit).unwrap();
    assert!(sim.read_register(TARGET, SHOTS).is_err());
    assert!(sim.read_register(RegisterId(1), 0).is_err());
    assert!(sim.write_register(TARGET, SHOTS, &[0]).is_err());
    assert!(sim.write_register(RegisterId(1), 0, &[0]).is_err());
    assert!(sim.write_register(TARGET, 0, &[0, 0]).is_err());
    assert!(sim.write_register(TARGET, 0, &[8]).is_err());
    assert!(sim.read_qubit(QubitId(0), SHOTS).is_err());
    assert!(sim.read_qubit(QubitId(u32::MAX), 0).is_err());
    assert!(sim.write_bit(BitId(u32::MAX), 0, true).is_err());
    assert!(sim.phase(SHOTS).is_err());
}

#[test]
fn reads_zero_beyond_the_state_and_grows_on_write() {
    let mut sim = Simulator::new(0);
    assert!(!sim.read_qubit(QubitId(40), 3).unwrap());
    assert_eq!(sim.bit_shots(BitId(40)).unwrap(), [0; 4]);

    sim.write_qubit(QubitId(40), 3, true).unwrap();
    sim.write_bit(BitId(9), 255, true).unwrap();
    assert_eq!(sim.qubit_shots(QubitId(40)).unwrap(), [8, 0, 0, 0]);
    assert_eq!(sim.bit_shots(BitId(9)).unwrap(), [0, 0, 0, 1 << 63]);

    sim.set_qubit_shots(QubitId(2), [1, 2, 3, 4]).unwrap();
    sim.set_bit_shots(BitId(70), [5, 6, 7, 8]).unwrap();
    assert_eq!(sim.qubit_shots(QubitId(2)).unwrap(), [1, 2, 3, 4]);
    assert_eq!(sim.bit_shots(BitId(70)).unwrap(), [5, 6, 7, 8]);
    assert!(sim.read_qubit(QubitId(40), 3).unwrap());

    sim.clear_for_shot();
    assert_eq!(sim.qubit_shots(QubitId(2)).unwrap(), [0; 4]);
    assert_eq!(sim.bit_shots(BitId(70)).unwrap(), [0; 4]);
}

#[test]
fn reads_a_register_into_a_buffer() {
    let wide: String = (0..70)
        .map(|q| format!("APPEND_TO_REGISTER q{q} r0\n"))
        .collect();
    let circuit = circuit(&wide);
    let mut sim = Simulator::new(0);
    sim.configure_for(&circuit).unwrap();
    let value = [0x0123_4567_89ab_cdef, 0x2a];
    sim.write_register(TARGET, 9, &value).unwrap();

    let mut buffer = [u64::MAX; 2];
    sim.read_register_into(TARGET, 9, &mut buffer).unwrap();
    assert_eq!(buffer, value);
    assert_eq!(sim.read_register(TARGET, 9).unwrap(), value);
    assert_eq!(sim.read_register(TARGET, 8).unwrap(), [0, 0]);

    assert!(sim.read_register_into(TARGET, 9, &mut [0; 1]).is_err());
    assert!(sim.read_register_into(TARGET, 9, &mut [0; 3]).is_err());
}

#[test]
fn ors_qubits_across_shots() {
    let mut sim = Simulator::new(0);
    let shots = [[1, 0, 0, 8], [6, 0, 0, 0], [0, 0, 0, 0]];
    for (qubit, shots) in (0..).zip(shots) {
        sim.set_qubit_shots(QubitId(qubit), shots).unwrap();
    }
    let qubits = [QubitId(0), QubitId(1), QubitId(2), QubitId(900)];
    assert_eq!(sim.or_qubit_shots(&qubits).unwrap(), [7, 0, 0, 8]);
    assert_eq!(sim.or_qubit_shots(&[]).unwrap(), [0; 4]);
    assert!(sim.or_qubit_shots(&[QubitId(u32::MAX)]).is_err());
}

#[test]
fn counts_executed_operations() {
    let circuit = circuit(INCREMENT);
    let sim = run(Simulator::with_counting(0), &circuit);

    let mut all = OpStats::default();
    sim.add_executed(SHOTS, &mut all).unwrap();
    let mut some = OpStats::default();
    sim.add_executed(100, &mut some).unwrap();
    for kind in [OpKind::Ccx, OpKind::Cx, OpKind::X] {
        assert_eq!(all.count(kind), 256);
        assert_eq!(some.count(kind), 100);
    }
    assert_eq!(all.num_instructions(), 3 * 256);
    assert_eq!(all.num_toffoli_like(), 256);
    assert!(sim.add_executed(SHOTS + 1, &mut all).is_err());
}

#[test]
fn counts_a_conditional_operation_where_it_ran() {
    let circuit = circuit(MEASURE_THEN_FLIP);
    let sim = run(Simulator::with_counting(11), &circuit);
    let measured = ones(sim.bit_shots(BitId(0)).unwrap());
    assert!(0 < measured && measured < 256, "{measured}");

    let mut executed = OpStats::default();
    sim.add_executed(SHOTS, &mut executed).unwrap();
    assert_eq!(executed.count(OpKind::XIf), measured);
    assert_eq!(executed.count(OpKind::Hmr), 256);
    assert_eq!(ones(sim.qubit_shots(QubitId(1)).unwrap()), measured);
}

#[test]
fn counts_each_operation_in_the_shots_it_ran_in() {
    // CX runs in every shot and again in a condition block, X in the block
    // and X_IF where b0 is set: the same kinds counted in every lane and in
    // some.
    let circuit = circuit(
        "HMR q0 b0
         CX q1 q2
         X q3 if b0
         PUSH_CONDITION if b0
         CX q4 q5
         X q6
         POP_CONDITION
         CCX q1 q2 q3",
    );
    let sim = run(Simulator::with_counting(5), &circuit);
    let b0 = sim.bit_shots(BitId(0)).unwrap();
    let set_below =
        |shots: usize| -> u64 { (0..shots).map(|k| (b0[k / 64] >> (k % 64)) & 1).sum() };
    assert!(0 < set_below(SHOTS) && set_below(SHOTS) < 256);
    for shots in [SHOTS, 100] {
        let mut executed = OpStats::default();
        sim.add_executed(shots, &mut executed).unwrap();
        let (every, set) = (shots as u64, set_below(shots));
        assert_eq!(executed.count(OpKind::Hmr), every);
        assert_eq!(executed.count(OpKind::Cx), every + set, "{shots}");
        assert_eq!(executed.count(OpKind::XIf), set);
        assert_eq!(executed.count(OpKind::X), set);
        assert_eq!(executed.count(OpKind::PushCondition), every);
        assert_eq!(executed.count(OpKind::PopCondition), every);
        assert_eq!(executed.count(OpKind::Ccx), every);
    }
}

#[test]
fn executed_equals_written_without_conditions() {
    let circuit = circuit(
        "INFO_TAG \"start\"
         X q0
         Z_POW q0 0.25
         Z_POW q1 0.125
         CCX q0 q1 q2
         CSWAP q0 q1 q2
         BIT_STORE1 b0",
    );
    let sim = run(Simulator::with_counting(0), &circuit);
    let mut executed = OpStats::default();
    sim.add_executed(SHOTS, &mut executed).unwrap();

    let mut written = OpStats::default();
    for _ in 0..SHOTS {
        written += &circuit.stats();
    }
    assert_eq!(executed, written);
    assert_eq!(executed.num_t_like(), 256);
    assert_eq!(executed.num_non_clifford(), 4 * 256);
}

#[test]
fn executed_counts_add_up_until_cleared() {
    let circuit = circuit(INCREMENT);
    let mut sim = run(Simulator::with_counting(0), &circuit);
    sim.clear_for_shot();
    sim.apply(&circuit).unwrap();
    let mut executed = OpStats::default();
    sim.add_executed(SHOTS, &mut executed).unwrap();
    assert_eq!(executed.count(OpKind::Ccx), 2 * 256);

    sim.clear_executed();
    let mut executed = OpStats::default();
    sim.add_executed(SHOTS, &mut executed).unwrap();
    assert_eq!(executed, OpStats::default());
}

#[test]
fn a_plain_simulator_has_no_executed_counts() {
    let circuit = circuit(INCREMENT);
    let mut sim = run(Simulator::new(0), &circuit);
    assert!(sim.add_executed(SHOTS, &mut OpStats::default()).is_err());
    sim.clear_executed();
}

#[test]
fn counting_does_not_change_the_results() {
    let circuit = increment_hmr();
    let plain = run(Simulator::new(3), &circuit);
    let counting = run(Simulator::with_counting(3), &circuit);
    assert_eq!(
        plain.bit_shots(BitId(0)).unwrap(),
        counting.bit_shots(BitId(0)).unwrap()
    );
    for shot in 0..SHOTS {
        assert_eq!(
            plain.read_register(TARGET, shot).unwrap(),
            counting.read_register(TARGET, shot).unwrap()
        );
    }
}

#[test]
fn reports_the_build() {
    let info = build_info();
    assert_eq!(info.upstream_tag, "v1.0.0-kickmix");
    assert_eq!(
        info.upstream_commit,
        "e8e4971bf44a51a1521a780ed29d1857fc653ee1"
    );
    // The build sets no `-march`, so only `CXXFLAGS` can turn AVX on.
    if option_env!("CXXFLAGS").is_none() {
        assert_eq!(info.b256, B256::Polyfill);
    }
}

#[test]
fn simulators_cross_threads() {
    fn assert_send<T: Send>() {}
    assert_send::<Simulator>();
}
