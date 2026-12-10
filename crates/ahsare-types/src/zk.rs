//! Pure-Rust R1CS Zero-Knowledge Witness Prover & Verifier using 3-party
//! MPC-in-the-head secret sharing and BLAKE3 Fiat-Shamir commitments.
//!
//! Private witness inputs are never stored in [`ZkProof`] and remain hidden
//! across every opened round while soundness is enforced over the Goldilocks
//! prime field `P = 2^64 - 2^32 + 1`.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// Goldilocks prime field modulus `P = 2^64 - 2^32 + 1`.
const GOLDILOCKS_P: u64 = 0xFFFF_FFFF_0000_0001;

/// Number of independent Fiat-Shamir MPC-in-the-head repetitions (`(2/3)^80 < 2^-46`).
const NUM_ROUNDS: usize = 80;

static ENTROPY_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Errors produced during R1CS witness proving or zero-knowledge verification.
#[derive(Debug, Clone, Eq, PartialEq, Error)]
pub enum ZkError {
    /// A constraint failed `⟨a, w⟩ * ⟨b, w⟩ == ⟨c, w⟩ (mod P)` during proving.
    #[error("R1CS constraint {constraint_index} is not satisfied by witness")]
    UnsatisfiedConstraint {
        /// Zero-based index of the violated constraint.
        constraint_index: usize,
    },

    /// A constraint referenced a wire index outside the witness assignment length.
    #[error(
        "constraint {constraint_index} references wire {wire} out of bounds (total wires: {total_wires})"
    )]
    WireOutOfBounds {
        /// Zero-based index of the constraint.
        constraint_index: usize,
        /// Referenced wire index.
        wire: usize,
        /// Total available wires (`public_inputs.len() + private_inputs.len()`).
        total_wires: usize,
    },

    /// A BLAKE3 commitment in a proof round did not match the opened party view.
    #[error("BLAKE3 commitment mismatch at round {round}, party {party}")]
    CommitmentMismatch {
        /// Round index.
        round: usize,
        /// Party index (`0..3`).
        party: usize,
    },

    /// The proof's Fiat-Shamir transcript root or challenge selection did not match.
    #[error("Fiat-Shamir transcript challenge mismatch")]
    ChallengeMismatch,

    /// The three parties' output shares failed to sum to zero modulo `P`.
    #[error("zero-sum check failed at round {round}, constraint {constraint_index}")]
    ZeroSumCheckFailed {
        /// Round index.
        round: usize,
        /// Constraint index.
        constraint_index: usize,
    },

    /// The opened party's recomputed multiplication share disagreed with `output_shares`.
    #[error("party output consistency failed at round {round}, constraint {constraint_index}")]
    ViewConsistencyFailed {
        /// Round index.
        round: usize,
        /// Constraint index.
        constraint_index: usize,
    },

    /// Structural mismatch in proof dimensions or round count.
    #[error("invalid proof format: {detail}")]
    InvalidProofFormat {
        /// Description of the malformed proof field.
        detail: String,
    },
}

/// Rank-1 Constraint System (R1CS) gate enforcing `⟨a, w⟩ * ⟨b, w⟩ == ⟨c, w⟩ (mod P)`.
///
/// Each vector stores sparse `(wire_index, coefficient)` pairs over the combined
/// assignment `w = [public_inputs..., private_inputs...]`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct R1csConstraint {
    /// Left linear combination `A`.
    pub a: Vec<(usize, i64)>,
    /// Right linear combination `B`.
    pub b: Vec<(usize, i64)>,
    /// Output linear combination `C`.
    pub c: Vec<(usize, i64)>,
}

impl R1csConstraint {
    /// Creates a new [`R1csConstraint`] enforcing `a * b == c`.
    pub fn new(a: Vec<(usize, i64)>, b: Vec<(usize, i64)>, c: Vec<(usize, i64)>) -> Self {
        Self { a, b, c }
    }
}

/// Witness assignment splitting public statement wires and hidden private wires.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZkWitness {
    /// Publicly known inputs occupying wire indices `0..public_inputs.len()`.
    pub public_inputs: Vec<i64>,
    /// Secret witness values occupying wire indices `public_inputs.len()..`.
    pub private_inputs: Vec<i64>,
}

impl ZkWitness {
    /// Creates a new [`ZkWitness`] from public and private wire assignments.
    pub fn new(public_inputs: Vec<i64>, private_inputs: Vec<i64>) -> Self {
        Self {
            public_inputs,
            private_inputs,
        }
    }
}

/// Single MPC-in-the-head repetition opening 2 of 3 secret-shared party views.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZkRoundProof {
    /// BLAKE3 commitments to all three parties' views `[C_0, C_1, C_2]`.
    pub commitments: [[u8; 32]; 3],
    /// First opened party index `p ∈ {0, 1, 2}`; the second opened party is `(p + 1) % 3`.
    pub opened_first_party: usize,
    /// Opening salt for party `p`.
    pub first_salt: [u8; 32],
    /// Opening salt for party `(p + 1) % 3`.
    pub second_salt: [u8; 32],
    /// Private wire shares held by party `p`.
    pub first_private_shares: Vec<u64>,
    /// Private wire shares held by party `(p + 1) % 3`.
    pub second_private_shares: Vec<u64>,
    /// Zero-sum mask shares held by party `p` (one per constraint).
    pub first_alpha: Vec<u64>,
    /// Zero-sum mask shares held by party `(p + 1) % 3` (one per constraint).
    pub second_alpha: Vec<u64>,
    /// Publicly checkable zero-sum output shares `[z_0, z_1, z_2]` per constraint.
    pub output_shares: [Vec<u64>; 3],
}

/// Non-interactive zero-knowledge proof for an R1CS constraint system using
/// BLAKE3 Fiat-Shamir commitments.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZkProof {
    /// Number of private wires (public wires are supplied by the verifier).
    pub private_wire_count: usize,
    /// Fiat-Shamir BLAKE3 root committing to statement + all round commitments.
    pub commitment_root: [u8; 32],
    /// Independent MPC-in-the-head repetition openings.
    pub rounds: Vec<ZkRoundProof>,
}

impl ZkProof {
    /// Returns the number of MPC-in-the-head repetitions in this proof.
    pub fn round_count(&self) -> usize {
        self.rounds.len()
    }

    /// Returns the BLAKE3 Fiat-Shamir commitment root.
    pub fn commitment_root(&self) -> [u8; 32] {
        self.commitment_root
    }
}

/// Generates a zero-knowledge [`ZkProof`] demonstrating that `witness` satisfies
/// every constraint in `constraints` without revealing `witness.private_inputs`.
pub fn prove_r1cs(
    constraints: &[R1csConstraint],
    witness: &ZkWitness,
) -> Result<ZkProof, ZkError> {
    let total_wires = witness.public_inputs.len() + witness.private_inputs.len();
    validate_wire_bounds(constraints, total_wires)?;

    let pub_field: Vec<u64> = witness.public_inputs.iter().copied().map(to_field).collect();
    let priv_field: Vec<u64> = witness
        .private_inputs
        .iter()
        .copied()
        .map(to_field)
        .collect();

    // Check plain witness satisfaction before constructing the zero-knowledge proof.
    for (idx, constraint) in constraints.iter().enumerate() {
        let a = eval_lc_full(&constraint.a, &pub_field, &priv_field);
        let b = eval_lc_full(&constraint.b, &pub_field, &priv_field);
        let c = eval_lc_full(&constraint.c, &pub_field, &priv_field);
        if mul_mod(a, b) != c {
            return Err(ZkError::UnsatisfiedConstraint {
                constraint_index: idx,
            });
        }
    }

    let mut prng = Blake3Prng::from_os_entropy();
    let priv_len = priv_field.len();
    let m = constraints.len();

    struct RoundArtifact {
        commitments: [[u8; 32]; 3],
        salts: [[u8; 32]; 3],
        priv_shares: [Vec<u64>; 3],
        alphas: [Vec<u64>; 3],
        output_shares: [Vec<u64>; 3],
    }

    let mut artifacts = Vec::with_capacity(NUM_ROUNDS);

    for round_idx in 0..NUM_ROUNDS {
        let salts = [prng.next_bytes32(), prng.next_bytes32(), prng.next_bytes32()];

        // 3-party additive secret sharing of private wires: s_0 + s_1 + s_2 == priv_field (mod P).
        let mut s0 = Vec::with_capacity(priv_len);
        let mut s1 = Vec::with_capacity(priv_len);
        let mut s2 = Vec::with_capacity(priv_len);
        for &w in &priv_field {
            let r0 = prng.next_field();
            let r1 = prng.next_field();
            let r2 = sub_mod(sub_mod(w, r0), r1);
            s0.push(r0);
            s1.push(r1);
            s2.push(r2);
        }
        let priv_shares = [s0, s1, s2];

        // 3-party additive secret sharing of zero for output masking: alpha_0 + alpha_1 + alpha_2 == 0.
        let mut a0 = Vec::with_capacity(m);
        let mut a1 = Vec::with_capacity(m);
        let mut a2 = Vec::with_capacity(m);
        for _ in 0..m {
            let r0 = prng.next_field();
            let r1 = prng.next_field();
            let r2 = sub_mod(0, add_mod(r0, r1));
            a0.push(r0);
            a1.push(r1);
            a2.push(r2);
        }
        let alphas = [a0, a1, a2];

        // Precompute each party's linear combinations across all constraints.
        let mut eval_a = [vec![0u64; m], vec![0u64; m], vec![0u64; m]];
        let mut eval_b = [vec![0u64; m], vec![0u64; m], vec![0u64; m]];
        let mut eval_c = [vec![0u64; m], vec![0u64; m], vec![0u64; m]];

        for party in 0..3 {
            let pub_slice = if party == 0 {
                pub_field.as_slice()
            } else {
                &[]
            };
            for (k, constraint) in constraints.iter().enumerate() {
                eval_a[party][k] =
                    eval_lc_party(&constraint.a, pub_slice, pub_field.len(), &priv_shares[party]);
                eval_b[party][k] =
                    eval_lc_party(&constraint.b, pub_slice, pub_field.len(), &priv_shares[party]);
                eval_c[party][k] =
                    eval_lc_party(&constraint.c, pub_slice, pub_field.len(), &priv_shares[party]);
            }
        }

        let mut output_shares = [vec![0u64; m], vec![0u64; m], vec![0u64; m]];
        for party in 0..3 {
            let next = (party + 1) % 3;
            for k in 0..m {
                output_shares[party][k] = compute_party_output(
                    eval_a[party][k],
                    eval_b[party][k],
                    eval_a[next][k],
                    eval_b[next][k],
                    eval_c[party][k],
                    alphas[party][k],
                );
            }
        }

        let commitments = [
            commit_party_view(
                round_idx,
                0,
                &salts[0],
                &priv_shares[0],
                &alphas[0],
                &output_shares[0],
            ),
            commit_party_view(
                round_idx,
                1,
                &salts[1],
                &priv_shares[1],
                &alphas[1],
                &output_shares[1],
            ),
            commit_party_view(
                round_idx,
                2,
                &salts[2],
                &priv_shares[2],
                &alphas[2],
                &output_shares[2],
            ),
        ];

        artifacts.push(RoundArtifact {
            commitments,
            salts,
            priv_shares,
            alphas,
            output_shares,
        });
    }

    let base_hash = hash_statement(constraints, &pub_field, priv_len);
    let mut root_hasher = blake3::Hasher::new();
    root_hasher.update(b"ahsare.zk.r1cs.root.v1");
    root_hasher.update(&base_hash);
    for art in &artifacts {
        for c in &art.commitments {
            root_hasher.update(c);
        }
        for out in &art.output_shares {
            hash_u64_slice(&mut root_hasher, out);
        }
    }
    let commitment_root = *root_hasher.finalize().as_bytes();

    let mut rounds = Vec::with_capacity(NUM_ROUNDS);
    for (round_idx, art) in artifacts.into_iter().enumerate() {
        let p = derive_challenge(&commitment_root, round_idx);
        let p_next = (p + 1) % 3;

        rounds.push(ZkRoundProof {
            commitments: art.commitments,
            opened_first_party: p,
            first_salt: art.salts[p],
            second_salt: art.salts[p_next],
            first_private_shares: art.priv_shares[p].clone(),
            second_private_shares: art.priv_shares[p_next].clone(),
            first_alpha: art.alphas[p].clone(),
            second_alpha: art.alphas[p_next].clone(),
            output_shares: art.output_shares,
        });
    }

    Ok(ZkProof {
        private_wire_count: priv_len,
        commitment_root,
        rounds,
    })
}

/// Verifies a zero-knowledge [`ZkProof`] against `constraints` and `public_inputs`
/// without access to the prover's private witness.
pub fn verify_r1cs(
    constraints: &[R1csConstraint],
    public_inputs: &[i64],
    proof: &ZkProof,
) -> Result<(), ZkError> {
    if proof.rounds.len() != NUM_ROUNDS {
        return Err(ZkError::InvalidProofFormat {
            detail: format!("expected {NUM_ROUNDS} rounds, found {}", proof.rounds.len()),
        });
    }

    let total_wires = public_inputs.len() + proof.private_wire_count;
    validate_wire_bounds(constraints, total_wires)?;

    let pub_field: Vec<u64> = public_inputs.iter().copied().map(to_field).collect();
    let m = constraints.len();

    // Recompute Fiat-Shamir root over statement + round commitments + output shares.
    let base_hash = hash_statement(constraints, &pub_field, proof.private_wire_count);
    let mut root_hasher = blake3::Hasher::new();
    root_hasher.update(b"ahsare.zk.r1cs.root.v1");
    root_hasher.update(&base_hash);
    for round in &proof.rounds {
        for c in &round.commitments {
            root_hasher.update(c);
        }
        for out in &round.output_shares {
            if out.len() != m {
                return Err(ZkError::InvalidProofFormat {
                    detail: format!("expected {m} output shares, found {}", out.len()),
                });
            }
            hash_u64_slice(&mut root_hasher, out);
        }
    }
    let expected_root = *root_hasher.finalize().as_bytes();
    if expected_root != proof.commitment_root {
        return Err(ZkError::ChallengeMismatch);
    }

    for (round_idx, round) in proof.rounds.iter().enumerate() {
        let expected_p = derive_challenge(&proof.commitment_root, round_idx);
        if round.opened_first_party != expected_p {
            return Err(ZkError::ChallengeMismatch);
        }

        if round.first_private_shares.len() != proof.private_wire_count
            || round.second_private_shares.len() != proof.private_wire_count
        {
            return Err(ZkError::InvalidProofFormat {
                detail: "private share vector length mismatch".to_string(),
            });
        }
        if round.first_alpha.len() != m || round.second_alpha.len() != m {
            return Err(ZkError::InvalidProofFormat {
                detail: "alpha mask vector length mismatch".to_string(),
            });
        }

        let p = round.opened_first_party;
        let p_next = (p + 1) % 3;

        let recomputed_first = commit_party_view(
            round_idx,
            p,
            &round.first_salt,
            &round.first_private_shares,
            &round.first_alpha,
            &round.output_shares[p],
        );
        if recomputed_first != round.commitments[p] {
            return Err(ZkError::CommitmentMismatch {
                round: round_idx,
                party: p,
            });
        }

        let recomputed_second = commit_party_view(
            round_idx,
            p_next,
            &round.second_salt,
            &round.second_private_shares,
            &round.second_alpha,
            &round.output_shares[p_next],
        );
        if recomputed_second != round.commitments[p_next] {
            return Err(ZkError::CommitmentMismatch {
                round: round_idx,
                party: p_next,
            });
        }

        let pub_slice_p = if p == 0 { pub_field.as_slice() } else { &[] };
        let pub_slice_next = if p_next == 0 {
            pub_field.as_slice()
        } else {
            &[]
        };

        for (k, constraint) in constraints.iter().enumerate() {
            // 1. All three parties' output shares must sum to zero modulo P.
            let sum = add_mod(
                add_mod(round.output_shares[0][k], round.output_shares[1][k]),
                round.output_shares[2][k],
            );
            if sum != 0 {
                return Err(ZkError::ZeroSumCheckFailed {
                    round: round_idx,
                    constraint_index: k,
                });
            }

            // 2. Party `p`'s output share must match honest computation from `(view_p, view_{p+1})`.
            let a_p = eval_lc_party(
                &constraint.a,
                pub_slice_p,
                pub_field.len(),
                &round.first_private_shares,
            );
            let b_p = eval_lc_party(
                &constraint.b,
                pub_slice_p,
                pub_field.len(),
                &round.first_private_shares,
            );
            let c_p = eval_lc_party(
                &constraint.c,
                pub_slice_p,
                pub_field.len(),
                &round.first_private_shares,
            );

            let a_next = eval_lc_party(
                &constraint.a,
                pub_slice_next,
                pub_field.len(),
                &round.second_private_shares,
            );
            let b_next = eval_lc_party(
                &constraint.b,
                pub_slice_next,
                pub_field.len(),
                &round.second_private_shares,
            );

            let expected_z =
                compute_party_output(a_p, b_p, a_next, b_next, c_p, round.first_alpha[k]);
            if expected_z != round.output_shares[p][k] {
                return Err(ZkError::ViewConsistencyFailed {
                    round: round_idx,
                    constraint_index: k,
                });
            }
        }
    }

    Ok(())
}

fn validate_wire_bounds(
    constraints: &[R1csConstraint],
    total_wires: usize,
) -> Result<(), ZkError> {
    for (idx, constraint) in constraints.iter().enumerate() {
        for &(wire, _) in constraint
            .a
            .iter()
            .chain(constraint.b.iter())
            .chain(constraint.c.iter())
        {
            if wire >= total_wires {
                return Err(ZkError::WireOutOfBounds {
                    constraint_index: idx,
                    wire,
                    total_wires,
                });
            }
        }
    }
    Ok(())
}

fn to_field(value: i64) -> u64 {
    if value >= 0 {
        (value as u64) % GOLDILOCKS_P
    } else {
        let abs = value.unsigned_abs() % GOLDILOCKS_P;
        if abs == 0 {
            0
        } else {
            GOLDILOCKS_P - abs
        }
    }
}

fn add_mod(a: u64, b: u64) -> u64 {
    ((a as u128 + b as u128) % GOLDILOCKS_P as u128) as u64
}

fn sub_mod(a: u64, b: u64) -> u64 {
    if a >= b {
        a - b
    } else {
        GOLDILOCKS_P - (b - a)
    }
}

fn mul_mod(a: u64, b: u64) -> u64 {
    ((a as u128 * b as u128) % GOLDILOCKS_P as u128) as u64
}

fn eval_lc_full(lc: &[(usize, i64)], pub_field: &[u64], priv_field: &[u64]) -> u64 {
    let mut acc = 0u64;
    for &(wire, coeff) in lc {
        let w = if wire < pub_field.len() {
            pub_field[wire]
        } else {
            priv_field[wire - pub_field.len()]
        };
        acc = add_mod(acc, mul_mod(w, to_field(coeff)));
    }
    acc
}

fn eval_lc_party(
    lc: &[(usize, i64)],
    pub_slice: &[u64],
    pub_len: usize,
    priv_shares: &[u64],
) -> u64 {
    let mut acc = 0u64;
    for &(wire, coeff) in lc {
        let w = if wire < pub_len {
            pub_slice.get(wire).copied().unwrap_or(0)
        } else {
            priv_shares[wire - pub_len]
        };
        acc = add_mod(acc, mul_mod(w, to_field(coeff)));
    }
    acc
}

fn compute_party_output(
    a_p: u64,
    b_p: u64,
    a_next: u64,
    b_next: u64,
    c_p: u64,
    alpha_p: u64,
) -> u64 {
    let cross = add_mod(
        mul_mod(a_p, b_p),
        add_mod(mul_mod(a_p, b_next), mul_mod(a_next, b_p)),
    );
    add_mod(sub_mod(cross, c_p), alpha_p)
}

fn commit_party_view(
    round_idx: usize,
    party: usize,
    salt: &[u8; 32],
    priv_shares: &[u64],
    alphas: &[u64],
    output_shares: &[u64],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ahsare.zk.r1cs.party.v1");
    hasher.update(&(round_idx as u64).to_le_bytes());
    hasher.update(&[party as u8]);
    hasher.update(salt);
    hash_u64_slice(&mut hasher, priv_shares);
    hash_u64_slice(&mut hasher, alphas);
    hash_u64_slice(&mut hasher, output_shares);
    *hasher.finalize().as_bytes()
}

fn hash_statement(
    constraints: &[R1csConstraint],
    pub_field: &[u64],
    private_wire_count: usize,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ahsare.zk.r1cs.stmt.v1");
    hasher.update(&(private_wire_count as u64).to_le_bytes());
    hash_u64_slice(&mut hasher, pub_field);
    hasher.update(&(constraints.len() as u64).to_le_bytes());
    for constraint in constraints {
        hash_lc(&mut hasher, &constraint.a);
        hash_lc(&mut hasher, &constraint.b);
        hash_lc(&mut hasher, &constraint.c);
    }
    *hasher.finalize().as_bytes()
}

fn hash_lc(hasher: &mut blake3::Hasher, lc: &[(usize, i64)]) {
    hasher.update(&(lc.len() as u64).to_le_bytes());
    for &(wire, coeff) in lc {
        hasher.update(&(wire as u64).to_le_bytes());
        hasher.update(&coeff.to_le_bytes());
    }
}

fn hash_u64_slice(hasher: &mut blake3::Hasher, slice: &[u64]) {
    hasher.update(&(slice.len() as u64).to_le_bytes());
    for &val in slice {
        hasher.update(&val.to_le_bytes());
    }
}

fn derive_challenge(commitment_root: &[u8; 32], round_idx: usize) -> usize {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ahsare.zk.r1cs.chal.v1");
    hasher.update(commitment_root);
    hasher.update(&(round_idx as u64).to_le_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest.as_bytes()[..8]);
    (u64::from_le_bytes(bytes) % 3) as usize
}

/// Deterministic BLAKE3 stream PRNG seeded from OS `RandomState` entropy + monotonic counter.
struct Blake3Prng {
    key: [u8; 32],
    counter: u64,
}

impl Blake3Prng {
    fn from_os_entropy() -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ahsare.zk.prng.seed.v1");
        for i in 0..4u64 {
            let state = RandomState::new();
            let mut h = state.build_hasher();
            h.write_u64(i);
            hasher.update(&h.finish().to_le_bytes());
        }
        let seq = ENTROPY_COUNTER.fetch_add(1, Ordering::Relaxed);
        hasher.update(&seq.to_le_bytes());
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        hasher.update(&nanos.to_le_bytes());

        Self {
            key: *hasher.finalize().as_bytes(),
            counter: 0,
        }
    }

    fn next_bytes32(&mut self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new_keyed(&self.key);
        hasher.update(&self.counter.to_le_bytes());
        self.counter = self.counter.wrapping_add(1);
        *hasher.finalize().as_bytes()
    }

    fn next_field(&mut self) -> u64 {
        loop {
            let block = self.next_bytes32();
            for chunk in block.chunks_exact(8) {
                let candidate = u64::from_le_bytes(chunk.try_into().expect("8-byte chunk"));
                if candidate < GOLDILOCKS_P {
                    return candidate;
                }
            }
        }
    }
}
