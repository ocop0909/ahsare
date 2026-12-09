//! Exact complex-amplitude state-vector quantum simulator.

use std::f64::consts::FRAC_1_SQRT_2;

/// Exact complex-amplitude `(re, im)` state-vector simulator over `2^num_qubits` states.
#[derive(Clone, Debug, PartialEq)]
pub struct QuantumSimulator {
    num_qubits: usize,
    state: Vec<(f64, f64)>,
}

impl QuantumSimulator {
    /// Creates a new simulator with `num_qubits` initialized to `|0...0>`.
    ///
    /// # Panics
    /// Panics if `num_qubits > 24` to prevent infeasible memory allocation.
    pub fn new(num_qubits: usize) -> Self {
        assert!(
            num_qubits <= 24,
            "num_qubits ({num_qubits}) exceeds maximum supported 24 qubits"
        );
        let dim = 1usize << num_qubits;
        let mut state = vec![(0.0, 0.0); dim];
        state[0] = (1.0, 0.0);
        Self { num_qubits, state }
    }

    /// Returns the number of simulated qubits.
    pub fn num_qubits(&self) -> usize {
        self.num_qubits
    }

    /// Returns the underlying complex state vector of length `2^num_qubits`.
    pub fn state_vector(&self) -> &[(f64, f64)] {
        &self.state
    }

    /// Applies the single-qubit Hadamard gate (`superpose`) to `qubit`.
    ///
    /// # Panics
    /// Panics if `qubit >= self.num_qubits()`.
    pub fn hadamard(&mut self, qubit: usize) {
        assert!(
            qubit < self.num_qubits,
            "qubit index {qubit} out of bounds for {} qubits",
            self.num_qubits
        );
        let step = 1usize << qubit;
        for i in 0..self.state.len() {
            if (i & step) == 0 {
                let j = i | step;
                let a = self.state[i];
                let b = self.state[j];
                self.state[i] = ((a.0 + b.0) * FRAC_1_SQRT_2, (a.1 + b.1) * FRAC_1_SQRT_2);
                self.state[j] = ((a.0 - b.0) * FRAC_1_SQRT_2, (a.1 - b.1) * FRAC_1_SQRT_2);
            }
        }
    }

    /// Applies the two-qubit Controlled-NOT gate (`entangle`) with `control` and `target`.
    ///
    /// # Panics
    /// Panics if `control` or `target` is out of bounds, or if `control == target`.
    pub fn cnot(&mut self, control: usize, target: usize) {
        assert!(
            control < self.num_qubits,
            "control qubit {control} out of bounds for {} qubits",
            self.num_qubits
        );
        assert!(
            target < self.num_qubits,
            "target qubit {target} out of bounds for {} qubits",
            self.num_qubits
        );
        assert_ne!(control, target, "control and target qubits must be distinct");

        let ctrl_mask = 1usize << control;
        let targ_mask = 1usize << target;
        for i in 0..self.state.len() {
            if (i & ctrl_mask) != 0 && (i & targ_mask) == 0 {
                self.state.swap(i, i | targ_mask);
            }
        }
    }

    /// Applies the single-qubit Z-rotation gate `Rz(theta)` to `qubit`.
    ///
    /// Applies `exp(-i * theta / 2)` to `|0>` amplitudes and `exp(+i * theta / 2)`
    /// to `|1>` amplitudes.
    ///
    /// # Panics
    /// Panics if `qubit >= self.num_qubits()`.
    pub fn rz(&mut self, qubit: usize, theta: f64) {
        assert!(
            qubit < self.num_qubits,
            "qubit index {qubit} out of bounds for {} qubits",
            self.num_qubits
        );
        let mask = 1usize << qubit;
        let half = theta * 0.5;
        let cos = half.cos();
        let sin = half.sin();

        for (idx, amp) in self.state.iter_mut().enumerate() {
            let (re, im) = *amp;
            if (idx & mask) == 0 {
                // Multiply by (cos - i*sin)
                *amp = (re * cos + im * sin, im * cos - re * sin);
            } else {
                // Multiply by (cos + i*sin)
                *amp = (re * cos - im * sin, im * cos + re * sin);
            }
        }
    }

    /// Returns the Born-rule measurement probability distribution over all `2^num_qubits` basis states.
    pub fn probabilities(&self) -> Vec<f64> {
        self.state
            .iter()
            .map(|&(re, im)| re * re + im * im)
            .collect()
    }

    /// Samples a classical bitstring of length `num_qubits` using a deterministic PRNG seeded by `seed`.
    pub fn measure_all(&self, seed: u64) -> Vec<u8> {
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;

        let u = (z >> 11) as f64 / ((1u64 << 53) as f64);
        let probs = self.probabilities();
        let mut cumulative = 0.0;
        let mut outcome = probs.len().saturating_sub(1);

        for (idx, &p) in probs.iter().enumerate() {
            cumulative += p;
            if u < cumulative {
                outcome = idx;
                break;
            }
        }

        (0..self.num_qubits)
            .map(|q| ((outcome >> q) & 1) as u8)
            .collect()
    }
}
