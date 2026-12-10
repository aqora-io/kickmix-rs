use kickmix::{Angle, BitId, Circuit, Op, OpKind, QubitId, QubitOrBit, Register};

/// The 3-qubit increment from upstream's `kickmix_format.md`.
const INCREMENT: &str = "\
# Conveniently define the 3-qubit register
APPEND_TO_REGISTER q0 r0
APPEND_TO_REGISTER q1 r0
APPEND_TO_REGISTER q2 r0
REGISTER r0 \"target\"

# Perform the increment
CCX q0 q1 q2
CX q0 q1
X q0
";

const KMB_MAGIC: [u8; 16] = [
    0xd7, 0x50, 0xc7, 0xd5, 0xc3, 0x29, 0xd3, 0x26, 0xe3, 0xcc, 0x9f, 0x68, 0x34, 0xf2, 0xb8, 0xbf,
];

fn increment() -> Circuit {
    Circuit::from_kmx(INCREMENT).unwrap()
}

#[test]
fn reads_the_registers_and_counts() {
    let circuit = increment();
    assert_eq!(circuit.num_qubits(), 3);
    assert_eq!(circuit.num_bits(), 0);
    assert_eq!(circuit.len(), 3);
    assert!(!circuit.is_empty());
    assert_eq!(
        circuit.registers(),
        [Register {
            name: "target".to_owned(),
            contents: (0..3).map(|q| QubitOrBit::Qubit(QubitId(q))).collect(),
        }]
    );
}

#[test]
fn iterates_the_operations() {
    let circuit = increment();
    let ops: Vec<Op> = circuit.ops().collect();
    assert_eq!(
        ops.iter().map(|op| op.kind).collect::<Vec<_>>(),
        [OpKind::Ccx, OpKind::Cx, OpKind::X]
    );
    assert_eq!(ops[0].control2, Some(QubitId(0)));
    assert_eq!(ops[0].control1, Some(QubitId(1)));
    assert_eq!(ops[0].target, Some(QubitId(2)));
    assert_eq!(ops[1].control2, None);
    assert_eq!(ops[1].control1, Some(QubitId(0)));
    assert_eq!(ops[1].target, Some(QubitId(1)));
    assert_eq!(ops[2].control1, None);
    assert_eq!(ops[2].target, Some(QubitId(0)));
}

#[test]
fn iterates_angles_bits_conditions_and_tags() {
    let circuit = Circuit::from_kmx(
        "INFO_TAG \"hello\"
         HMR q3 b1
         Z_POW q0 0.25 if b1
         INFO_TAG \"again\"
         BIT_STORE1 b2",
    )
    .unwrap();
    let ops: Vec<Op> = circuit.ops().collect();
    assert_eq!(
        ops.iter().map(|op| op.kind).collect::<Vec<_>>(),
        [
            OpKind::InfoTag,
            OpKind::Hmr,
            OpKind::ZPowIf,
            OpKind::InfoTag,
            OpKind::BitStore1
        ]
    );
    assert_eq!(ops[0].info_tag, "hello");
    assert_eq!(ops[1].target, Some(QubitId(3)));
    assert_eq!(ops[1].bit_target, Some(BitId(1)));
    assert_eq!(ops[2].condition, Some(BitId(1)));
    assert_eq!(ops[2].angle, Angle::from_bits(1 << 125));
    assert_eq!(ops[2].angle.as_half_turns_f64(), 0.25);
    assert_eq!(ops[3].info_tag, "again");
    assert_eq!(ops[4].bit_target, Some(BitId(2)));
    assert_eq!(circuit.num_qubits(), 4);
    assert_eq!(circuit.num_bits(), 3);
}

#[test]
fn round_trips_kmx() {
    let circuit = increment();
    let text = circuit.to_kmx();
    assert_eq!(Circuit::from_kmx(&text).unwrap(), circuit);
    assert_eq!(circuit.to_string(), text);
    assert_eq!(text.parse::<Circuit>().unwrap(), circuit);
    assert_eq!(circuit.clone(), circuit);
    assert_ne!(Circuit::from_kmx("X q0").unwrap(), circuit);
}

#[test]
fn round_trips_kmb() {
    let circuit = increment();
    let bytes = circuit.to_kmb().unwrap();
    assert_eq!(bytes[..16], KMB_MAGIC);
    assert_eq!(Circuit::from_kmb(&bytes).unwrap(), circuit);
}

#[test]
fn from_bytes_detects_the_format() {
    let circuit = increment();
    assert_eq!(Circuit::from_bytes(INCREMENT.as_bytes()).unwrap(), circuit);
    assert_eq!(
        Circuit::from_bytes(&circuit.to_kmb().unwrap()).unwrap(),
        circuit
    );
}

#[test]
fn empty_input_is_an_empty_circuit() {
    for circuit in [
        Circuit::from_kmx("").unwrap(),
        Circuit::from_bytes(&[]).unwrap(),
    ] {
        assert!(circuit.is_empty());
        assert_eq!(circuit.num_qubits(), 0);
        assert_eq!(circuit.registers(), []);
        assert_eq!(circuit.ops().count(), 0);
    }
}

#[test]
fn reports_parse_errors() {
    let error = Circuit::from_kmx("test").unwrap_err();
    assert!(
        error.message().contains("unknown operation name"),
        "{error}"
    );

    let error = Circuit::from_kmb(INCREMENT.as_bytes()).unwrap_err();
    assert!(error.message().contains("magic bytes"), "{error}");
    let error = Circuit::from_kmb(&[]).unwrap_err();
    assert!(error.message().contains("magic bytes"), "{error}");
}

/// The example in the Python package's `OperationStatistics` documentation.
#[test]
fn counts_operations_like_upstream() {
    let stats = Circuit::from_kmx(
        "X q0
         CCX q0 q1 q2 if b0
         Z_POW q0 0.5
         Z_POW q0 0.25
         Z_POW q0 -0.25 if b0
         Z_POW q0 0.125",
    )
    .unwrap()
    .stats();
    assert_eq!(stats.num_toffoli_like(), 1);
    assert_eq!(stats.num_t_like(), 2);
    assert_eq!(stats.num_z_pow(4..), 1);
    assert_eq!(stats.num_z_pow(..), 4);
    assert_eq!(stats.num_non_clifford(), 4);
    assert_eq!(stats.num_instructions(), 6);
    assert_eq!(stats.count(OpKind::X), 1);
    assert_eq!(stats.count(OpKind::Ccx), 0);
    assert_eq!(stats.count(OpKind::CcxIf), 1);
    assert_eq!(stats.count(OpKind::ZPow) + stats.count(OpKind::ZPowIf), 4);
}

#[test]
fn angles_know_their_clifford_level() {
    assert_eq!(Angle::ZERO.clifford_hierarchy_level(), 0);
    assert_eq!(Angle::HALF_TURN.clifford_hierarchy_level(), 1);
    assert_eq!(Angle::from_bits(1 << 125).clifford_hierarchy_level(), 3);
    assert_eq!(Angle::from_bits(1).clifford_hierarchy_level(), 128);
    assert_eq!(Angle::HALF_TURN.as_half_turns_f64(), 1.0);
    assert_eq!(Angle::HALF_TURN.to_bits(), 1 << 127);
}

#[test]
fn op_kinds_use_upstream_bytes_and_names() {
    assert_eq!(OpKind::ALL.len(), 39);
    for kind in OpKind::ALL {
        assert_eq!(OpKind::from_u8(kind as u8), Some(kind));
    }
    assert_eq!(OpKind::Ccx as u8, 0x31);
    assert_eq!(OpKind::HmrIf as u8, 0xD0);
    assert_eq!(OpKind::ZPowIf.name(), "Z_POW_IF");
    assert_eq!(OpKind::from_u8(0x02), None);
}

#[test]
fn computes_costs() {
    let circuit = increment();
    assert_eq!(circuit.ccz_state_weight_estimate(), 1);
    assert_eq!(circuit.max_condition_depth(), 0);

    // The example in the Python package's documentation of `reaction_depth`.
    let chained = Circuit::from_kmx("CCX q0 q1 q2\nCCX q2 q3 q4").unwrap();
    assert_eq!(chained.reaction_depth().unwrap(), 2);

    let nested = Circuit::from_kmx(
        "HMR q0 b0
         PUSH_CONDITION if b0
         HMR q1 b1
         PUSH_CONDITION if b1
         X q2
         POP_CONDITION
         POP_CONDITION",
    )
    .unwrap();
    assert_eq!(nested.max_condition_depth(), 2);
}

/// The diagram in upstream's documentation of `Circuit.text_diagram`.
#[test]
fn draws_a_text_diagram() {
    let circuit = Circuit::from_kmx("X q0\nCX q0 q1\nCCX q0 q1 q2").unwrap();
    let expected = "\
q0: -X-@-@-
       | |
q1: ---X-@-
         |
q2: -----X-";
    assert_eq!(circuit.text_diagram().unwrap().trim_end(), expected);
    assert!(circuit.svg_diagram().unwrap().contains("<svg"));
    assert!(circuit.html_diagram().unwrap().contains("<svg"));
    assert!(circuit.flame_chart_svg().unwrap().contains("<svg"));
}

#[test]
fn circuits_cross_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Circuit>();
}
