// A separate test process keeps the permanently installed backend out of
// the language unit tests. No GPU hardware is required for this check.
#[test]
fn an_installed_backend_prevents_duplicate_dispatch_during_proof_search() {
    let source = "fn f(n: Int) -> Int:\n    ensures result >= n\n    return n + 1\n\nprint(f(1))\n";
    assert!(ahsare_lang::proof_race_allowed(source));
    assert!(ahsare_lang::install_f32_matmul(|_, _, _| unreachable!()));
    assert!(!ahsare_lang::proof_race_allowed(source));
}
