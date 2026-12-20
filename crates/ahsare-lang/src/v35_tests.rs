//! Tests for the v35 changes (docs/DESIGN_V35.md): `ahsare prove` follows "the same
//! elements" through a loop that swaps under an `if`, so a partition is proved whole: the
//! split point, both sides, and the elements it was given.

use super::*;

fn proved(src: &str) -> ProveReport {
    prove_source(src, &ProveOptions::default())
}

fn function<'a>(report: &'a ProveReport, name: &str) -> &'a ProvedFunction {
    assert!(report.error.is_none(), "{:?}", report.error);
    report
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no result for `{name}` in {:?}", report.functions))
}

fn all_proved(src: &str, name: &str) {
    let report = proved(src);
    let f = function(&report, name);
    assert_eq!(f.status, "proved", "{name}: {f:?}");
    assert!(
        f.lines.iter().all(|l| l.status == "proved"),
        "{name}: {f:?}"
    );
}

/// A partition around `p`: what is below `p` is moved to the front by a swap under an `if`.
const PARTITION: &str = "\
fn partition(xs: List[Int], p: Int) -> Int:
    ensures result >= 0 and result <= len(xs)
    ensures all([xs[j] < p for j in 0..result])
    ensures all([xs[j] >= p for j in result..len(xs)])
    ensures xs.sorted == old(xs).sorted
    k = 0
    for i in 0..len(xs):
        invariant k >= 0 and k <= i
        invariant all([xs[j] < p for j in 0..k])
        invariant all([xs[j] >= p for j in k..i])
        if xs[i] < p:
            t = xs[i]
            xs[i] = xs[k]
            xs[k] = t
            k += 1
    return k
";

#[test]
fn a_partition_is_proved_whole() {
    all_proved(PARTITION, "partition");
}

#[test]
fn a_swap_under_an_if_keeps_the_elements_beside_a_loop_statement() {
    // The loop line about every element sits beside "the same elements": both are proved.
    let src = "\
fn part(xs: List[Int], p: Int) -> Int:
    ensures xs.sorted == old(xs).sorted
    k = 0
    for i in 0..len(xs):
        invariant k >= 0 and k <= i
        invariant all([xs[j] >= p for j in k..i])
        if xs[i] < p:
            t = xs[i]
            xs[i] = xs[k]
            xs[k] = t
            k += 1
    return k
";
    all_proved(src, "part");
}

#[test]
fn a_partition_that_overwrites_instead_of_swapping_is_not_proved() {
    // `xs[k] = xs[i]` without putting `xs[k]` back loses an element.
    let src = PARTITION.replace("            xs[i] = xs[k]\n", "");
    let report = proved(&src);
    let f = function(&report, "partition");
    assert_ne!(f.status, "proved", "{f:?}");
    let same = f
        .lines
        .iter()
        .find(|l| l.text.contains("old(xs).sorted"))
        .unwrap_or_else(|| panic!("{f:?}"));
    assert_ne!(same.status, "proved", "{f:?}");
}

#[test]
fn a_partition_that_swaps_the_wrong_way_round_breaks_its_line() {
    // Comparing with `>` puts the large elements in front: a counterexample is found.
    let src = PARTITION.replace("if xs[i] < p:", "if xs[i] > p:");
    let report = proved(&src);
    let f = function(&report, "partition");
    assert_eq!(f.status, "failed", "{f:?}");
}
