fn proof_lint_value() -> u8 {
    return 1;
}

#[test]
fn proof_red_run_wire() {
    assert_eq!(proof_lint_value(), 1);
    panic!("proof red run fails in raktar-wire");
}
