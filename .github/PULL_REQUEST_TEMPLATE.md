# Pull Request Checklist

Thank you for contributing to Ahsare! Please ensure your pull request meets the following verification standards before requesting review:

- [ ] **Strict Compiler Warnings**: `RUSTFLAGS="-D warnings" cargo test --workspace` passes cleanly without warnings or errors.
- [ ] **Studio Headless Check**: `cargo run --release -p ahsare-studio -- --headless-check` executes successfully.
- [ ] **Apples-to-Apples Benchmarks**: `cargo run --release -p ahsare-cli -- bench` and/or `python3 scripts/bench_pytorch.py` verify performance claims.
- [ ] **Documentation**: Public types and functions include concise docstrings and documentation files have been updated if APIs changed.
- [ ] **Test Coverage**: New unit tests or integration tests are included for all bug fixes and new features.

---
### Description of Changes
Please provide a clear overview of your changes and reference any related issues.
