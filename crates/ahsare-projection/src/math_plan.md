# Implementation Plan

1. **`crates/ahsare-projection`**:
   - Create `math.rs` implementing `project_math_formula(func: &FnDef) -> String`:
     - Signature line: `f_name(x : ℤ, y : ℤ) -> ℤ` (or `ℝ`, `𝔹`, `secret(·)`, `m · s⁻¹`, `USD`, `|ψ⟩` for `Qubit`).
     - Formula body mapping.
   - Export `project_math_formula` in `lib.rs`.
   - Add unit tests.

2. **`crates/ahsare-studio`**:
   - Add `FreeformTemplate::KafeKasasi` as first entry in `FreeformTemplate::ALL` and default startup.
   - Add `ViewMode::MathFormula` to `ViewMode`.
