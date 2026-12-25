//! Admission limits for host-side operations on a project.
pub(super) fn team_batch(n: usize) -> bool {
    n <= 64
}
pub(super) fn assignment_count(n: usize) -> bool {
    n <= 256
}
pub(super) fn version_bytes(n: usize) -> bool {
    n <= 8388608
}
pub(super) fn grammar_options(n: usize) -> bool {
    n <= 32
}
pub(super) fn packed_decisions(n: usize) -> bool {
    n <= 16
}
pub(super) fn migration_fields(n: usize) -> bool {
    n <= 64
}
