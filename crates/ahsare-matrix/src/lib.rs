//! Ahsare matrix engine.
//!
//! Provides five complementary matrix representations and fused kernels:
//! - [`DenseMatF32`]: Baseline `f32` row-major dense matrix.
//! - [`BitMat158`]: 1.58-bit ternary `{-1, 0, +1}` matrix packed 4 weights/byte with add-only matmul.
//! - [`SparseZeroSkipMat`]: CSR 2:4 structured / thresholded sparse matrix skipping zero weights & activations.
//! - [`LowRankMat`]: Factorized `U · V` low-rank matrix with zero-allocation inference.
//! - [`FusedFfnKernel`]: Zero-DRAM L1-tiled fused `RMSNorm -> BitMat158 -> SiLU -> BitMat158` kernel.

pub mod bitmat;
pub mod dense;
pub mod error;
pub mod fused_ffn;
pub mod lowrank;
pub mod sparse;

pub use bitmat::{active_simd_backend, BitMat158};
pub use dense::DenseMatF32;
pub use error::MatrixError;
pub use fused_ffn::{rms_norm_row, silu, FusedFfnKernel, RMS_NORM_EPS};
pub use lowrank::LowRankMat;
pub use sparse::SparseZeroSkipMat;

#[cfg(test)]
mod audit_tests;

#[inline]
pub(crate) fn checked_numel(rows: usize, cols: usize) -> Result<usize, MatrixError> {
    rows.checked_mul(cols)
        .ok_or_else(|| MatrixError::DimensionMismatch {
            expected: "non-overflowing matrix dimensions".to_string(),
            found: format!("{rows}x{cols}"),
        })
}

#[inline]
pub(crate) fn validate_matmul_dims(
    batch: usize,
    rows: usize,
    cols: usize,
    x_len: usize,
    out_len: usize,
) -> Result<(), MatrixError> {
    let expected_x = checked_numel(batch, rows)?;
    if x_len != expected_x {
        return Err(MatrixError::DimensionMismatch {
            expected: format!("x.len() == {expected_x} ({batch}x{rows})"),
            found: x_len.to_string(),
        });
    }
    let expected_out = checked_numel(batch, cols)?;
    if out_len != expected_out {
        return Err(MatrixError::DimensionMismatch {
            expected: format!("out.len() == {expected_out} ({batch}x{cols})"),
            found: out_len.to_string(),
        });
    }
    Ok(())
}

/// SplitMix64 deterministic PRNG returning an `f32` in `[-1.0, 1.0]`.
#[inline]
pub(crate) fn next_prng_f32(state: &mut u64) -> f32 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    // Map upper 24 bits to [0, 1) then [-1.0, 1.0).
    let unit = ((z >> 40) as f32) / ((1u32 << 24) as f32);
    unit * 2.0 - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn max_abs_diff(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b.iter())
            .map(|(&x, &y)| (x - y).abs())
            .fold(0.0_f32, f32::max)
    }

    fn make_deterministic_vec(len: usize, seed: u64) -> Vec<f32> {
        let mut s = seed;
        (0..len).map(|_| next_prng_f32(&mut s)).collect()
    }

    #[test]
    fn test_dense_matmul_and_errors() {
        let a = DenseMatF32::new(2, 3, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
        assert_eq!(a.memory_bytes(), 24);
        let mut out = vec![0.0; 6];
        let x_valid = vec![1.0, 0.5, -1.0, 2.0];
        a.matmul(&x_valid, 2, &mut out).unwrap();
        assert_eq!(out, vec![3.0, 4.5, 6.0, 7.0, 8.0, 9.0]);

        // Zero batch succeeds cleanly.
        let mut empty_out = Vec::new();
        a.matmul(&[], 0, &mut empty_out).unwrap();

        let err = DenseMatF32::new(2, 3, vec![1.0]).unwrap_err();
        assert!(matches!(err, MatrixError::DimensionMismatch { .. }));

        let err = a.matmul(&[1.0], 1, &mut out[..3]).unwrap_err();
        assert!(matches!(err, MatrixError::DimensionMismatch { .. }));
    }

    #[test]
    fn test_bitmat158_memory_reduction_exact() {
        let dense = DenseMatF32::deterministic_init(256, 512, 42);
        let bitmat = BitMat158::from_f32_absmean(&dense.data, 256, 512).unwrap();

        assert_eq!(dense.memory_bytes(), 524_288);
        assert_eq!(bitmat.memory_bytes(), 32_772);
        let ratio = dense.memory_bytes() as f64 / bitmat.memory_bytes() as f64;
        assert!(ratio > 15.99 && ratio < 16.01, "ratio was {ratio}");
    }

    #[test]
    fn test_bitmat158_matmul_add_only_parity() {
        // Test unaligned dimensions too (e.g. 37 x 29, batch = 5)
        let rows = 37;
        let cols = 29;
        let batch = 5;
        let dense = DenseMatF32::deterministic_init(rows, cols, 1234);
        let bitmat = BitMat158::from_f32_absmean(&dense.data, rows, cols).unwrap();
        let x = make_deterministic_vec(batch * rows, 99);

        let mut actual = vec![0.0; batch * cols];
        bitmat.matmul_add_only(&x, batch, &mut actual).unwrap();

        // Naive reference using unpacked {-1, 0, +1} * scale
        let mut expected = vec![0.0; batch * cols];
        for b in 0..batch {
            for c in 0..cols {
                let mut acc = 0.0_f32;
                for r in 0..rows {
                    let q = bitmat.get(r, c) as f32;
                    acc += x[b * rows + r] * q;
                }
                expected[b * cols + c] = acc * bitmat.scale;
            }
        }

        let diff = max_abs_diff(&actual, &expected);
        assert!(diff < 1e-4, "BitMat158 parity diff too large: {diff}");
    }

    #[test]
    fn test_bitmat158_from_ternary_i8() {
        let weights = vec![1i8, -1, 0, 1, 0, -1, 1, 1, -1, 0, 0, 1];
        let bm = BitMat158::from_ternary_i8(&weights, 3, 4, 0.25).unwrap();
        let x = vec![2.0, -4.0, 8.0, 1.0, 0.5, -2.0];
        let mut out = vec![0.0; 8];
        bm.matmul_add_only(&x, 2, &mut out).unwrap();

        let mut expected = vec![0.0; 8];
        for b in 0..2 {
            for c in 0..4 {
                let mut acc = 0.0;
                for r in 0..3 {
                    acc += x[b * 3 + r] * weights[r * 4 + c] as f32;
                }
                expected[b * 4 + c] = acc * 0.25;
            }
        }
        assert!(max_abs_diff(&out, &expected) < 1e-6);
    }

    #[test]
    fn test_sparse_zero_skip_2_4_parity_and_activation_skip() {
        let rows = 32;
        let cols = 64;
        let batch = 4;
        let dense = DenseMatF32::deterministic_init(rows, cols, 777);
        let sparse = SparseZeroSkipMat::from_2_4_structured(&dense.data, rows, cols).unwrap();

        assert!(
            sparse.sparsity_ratio() >= 0.5,
            "expected >= 50% sparsity, got {}",
            sparse.sparsity_ratio()
        );
        assert!(sparse.memory_bytes() < dense.memory_bytes());

        // Inject exact zeros into x to exercise activation zero-skipping.
        let mut x = make_deterministic_vec(batch * rows, 314);
        for i in (0..x.len()).step_by(3) {
            x[i] = 0.0;
        }

        let mut actual = vec![0.0; batch * cols];
        sparse.matmul_zero_skip(&x, batch, &mut actual).unwrap();

        // Build dense masked 2:4 reference directly from dense.data.
        let mut masked_dense = vec![0.0_f32; rows * cols];
        for r in 0..rows {
            for c0 in (0..cols).step_by(4) {
                let mut chunk = [
                    (dense.data[r * cols + c0].abs(), 0usize),
                    (dense.data[r * cols + c0 + 1].abs(), 1usize),
                    (dense.data[r * cols + c0 + 2].abs(), 2usize),
                    (dense.data[r * cols + c0 + 3].abs(), 3usize),
                ];
                chunk.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                for &(_, idx) in &chunk[..2] {
                    masked_dense[r * cols + c0 + idx] = dense.data[r * cols + c0 + idx];
                }
            }
        }
        let ref_mat = DenseMatF32::new(rows, cols, masked_dense).unwrap();
        let mut expected = vec![0.0; batch * cols];
        ref_mat.matmul(&x, batch, &mut expected).unwrap();

        let diff = max_abs_diff(&actual, &expected);
        assert!(diff < 1e-4, "SparseZeroSkipMat parity diff: {diff}");
    }

    #[test]
    fn test_sparse_from_threshold() {
        let weights = vec![0.01, -0.5, 0.0, 0.2, -0.02, 0.8, 0.0, -0.4];
        let sp = SparseZeroSkipMat::from_threshold(&weights, 2, 4, 0.05).unwrap();
        assert_eq!(sp.values, vec![-0.5, 0.2, 0.8, -0.4]);
        assert_eq!(sp.col_idx, vec![1, 3, 1, 3]);
        assert!((sp.sparsity_ratio() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn test_low_rank_mat_factorized_parity_and_errors() {
        let rows = 48;
        let cols = 64;
        let rank = 8;
        let batch = 5;

        let lr = LowRankMat::deterministic_init(rows, cols, rank, 2025).unwrap();
        assert_eq!(lr.memory_bytes(), (rows * rank + rank * cols) * 4);

        let x = make_deterministic_vec(batch * rows, 55);
        let mut scratch = vec![0.0; batch * rank];
        let mut actual = vec![0.0; batch * cols];
        lr.matmul_factorized(&x, batch, &mut scratch, &mut actual)
            .unwrap();

        // Reconstruct dense W = U * V and compare.
        let mut w_dense = vec![0.0; rows * cols];
        for i in 0..rows {
            for j in 0..cols {
                let mut sum = 0.0;
                for r in 0..rank {
                    sum += lr.u[i * rank + r] * lr.v[r * cols + j];
                }
                w_dense[i * cols + j] = sum;
            }
        }
        let ref_dense = DenseMatF32::new(rows, cols, w_dense).unwrap();
        let mut expected = vec![0.0; batch * cols];
        ref_dense.matmul(&x, batch, &mut expected).unwrap();

        let diff = max_abs_diff(&actual, &expected);
        assert!(diff < 1e-4, "LowRankMat parity diff: {diff}");

        // InvalidRank checks
        assert_eq!(
            LowRankMat::deterministic_init(16, 32, 0, 1).unwrap_err(),
            MatrixError::InvalidRank(0)
        );
        assert_eq!(
            LowRankMat::deterministic_init(16, 32, 17, 1).unwrap_err(),
            MatrixError::InvalidRank(17)
        );

        // Insufficient scratch check
        let mut tiny_scratch = vec![0.0; batch * rank - 1];
        assert!(matches!(
            lr.matmul_factorized(&x, batch, &mut tiny_scratch, &mut actual),
            Err(MatrixError::DimensionMismatch { .. })
        ));
    }

    #[test]
    fn test_fused_ffn_kernel_parity() {
        let dim = 64;
        let hidden = 150; // Deliberately non-multiple of tile_size=64 to test tail tile
        let tile_size = 64;
        let batch = 3;

        let w1_dense = DenseMatF32::deterministic_init(dim, hidden, 101);
        let w2_dense = DenseMatF32::deterministic_init(hidden, dim, 202);
        let w1 = BitMat158::from_f32_absmean(&w1_dense.data, dim, hidden).unwrap();
        let w2 = BitMat158::from_f32_absmean(&w2_dense.data, hidden, dim).unwrap();

        let kernel = FusedFfnKernel::new(dim, hidden, tile_size, w1.clone(), w2.clone()).unwrap();
        let x = make_deterministic_vec(batch * dim, 303);

        let mut tile_scratch = vec![0.0; batch * dim + tile_size];
        let mut actual = vec![0.0; batch * dim];
        kernel
            .forward(&x, batch, &mut tile_scratch, &mut actual)
            .unwrap();

        // Unfused reference: RMSNorm(x) -> w1 -> SiLU -> w2
        let mut x_norm = vec![0.0; batch * dim];
        for b in 0..batch {
            rms_norm_row(
                &x[b * dim..(b + 1) * dim],
                &mut x_norm[b * dim..(b + 1) * dim],
            );
        }
        let mut h = vec![0.0; batch * hidden];
        w1.matmul_add_only(&x_norm, batch, &mut h).unwrap();
        for v in h.iter_mut() {
            *v = silu(*v);
        }
        let mut expected = vec![0.0; batch * dim];
        w2.matmul_add_only(&h, batch, &mut expected).unwrap();

        let diff = max_abs_diff(&actual, &expected);
        assert!(diff < 1e-3, "FusedFfnKernel parity diff: {diff}");
    }

    #[test]
    fn test_edge_cases_and_error_paths() {
        // BitMat158 all-zero matrix
        let zeros = vec![0.0_f32; 15];
        let bm_zero = BitMat158::from_f32_absmean(&zeros, 3, 5).unwrap();
        assert_eq!(bm_zero.scale, 0.0);
        let mut out = vec![99.0_f32; 10];
        bm_zero.matmul_add_only(&[1.0; 6], 2, &mut out).unwrap();
        assert_eq!(out, vec![0.0; 10]);

        // SparseZeroSkipMat with non-multiple-of-4 columns and all-zero activations
        let sp =
            SparseZeroSkipMat::from_2_4_structured(&[1.0, -3.0, 2.0, -4.0, 5.0], 1, 5).unwrap();
        let mut sp_out = vec![7.0; 5];
        sp.matmul_zero_skip(&[0.0], 1, &mut sp_out).unwrap();
        assert_eq!(sp_out, vec![0.0; 5]);

        // FusedFfnKernel error checks (tile_size == 0, shape mismatch, small scratch)
        let w1 = BitMat158::from_f32_absmean(&[1.0; 16], 4, 4).unwrap();
        let w2 = BitMat158::from_f32_absmean(&[1.0; 16], 4, 4).unwrap();
        assert!(matches!(
            FusedFfnKernel::new(4, 4, 0, w1.clone(), w2.clone()),
            Err(MatrixError::DimensionMismatch { .. })
        ));
        assert!(matches!(
            FusedFfnKernel::new(4, 8, 2, w1.clone(), w2.clone()),
            Err(MatrixError::DimensionMismatch { .. })
        ));
        let k = FusedFfnKernel::new(4, 4, 8, w1, w2).unwrap();
        let mut small_scratch = vec![0.0; 11]; // needs >= 1*4 + 8 = 12
        let mut ffn_out = vec![0.0; 4];
        assert!(matches!(
            k.forward(&[1.0; 4], 1, &mut small_scratch, &mut ffn_out),
            Err(MatrixError::DimensionMismatch { .. })
        ));
        // Batch == 0 succeeds cleanly
        let mut exact_scratch = vec![0.0; 8];
        let mut empty_out = Vec::new();
        k.forward(&[], 0, &mut exact_scratch, &mut empty_out)
            .unwrap();
    }

    fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
        assert_eq!(a.len(), b.len());
        let mut dot = 0.0_f64;
        let mut na = 0.0_f64;
        let mut nb = 0.0_f64;
        for (&x, &y) in a.iter().zip(b.iter()) {
            let xf = x as f64;
            let yf = y as f64;
            dot += xf * yf;
            na += xf * xf;
            nb += yf * yf;
        }
        if na == 0.0 || nb == 0.0 {
            return if na == 0.0 && nb == 0.0 { 1.0 } else { 0.0 };
        }
        dot / (na.sqrt() * nb.sqrt())
    }

    #[test]
    fn test_bitmat158_tmac_simd_cosine_parity() {
        assert!(!active_simd_backend().is_empty());

        for &(rows, cols, batch) in &[(256usize, 512usize, 8usize), (37, 29, 5)] {
            let dense = DenseMatF32::deterministic_init(rows, cols, 1234 + rows as u64);
            let bitmat = BitMat158::from_f32_absmean(&dense.data, rows, cols).unwrap();
            let x = make_deterministic_vec(batch * rows, 99 + cols as u64);

            let mut exact = vec![0.0_f32; batch * cols];
            bitmat.matmul_add_only(&x, batch, &mut exact).unwrap();

            let mut tmac = vec![0.0_f32; batch * cols];
            bitmat.matmul_tmac_simd(&x, batch, &mut tmac).unwrap();

            let cos = cosine_similarity(&exact, &tmac);
            assert!(
                cos >= 0.998,
                "BitMat158 T-MAC SIMD cosine similarity too low for ({rows}, {cols}, {batch}): {cos}"
            );
        }

        // All-zero input must yield exact zeros.
        let dense = DenseMatF32::deterministic_init(37, 29, 42);
        let bitmat = BitMat158::from_f32_absmean(&dense.data, 37, 29).unwrap();
        let x_zero = vec![0.0_f32; 5 * 37];
        let mut tmac_zero = vec![99.0_f32; 5 * 29];
        bitmat.matmul_tmac_simd(&x_zero, 5, &mut tmac_zero).unwrap();
        assert_eq!(tmac_zero, vec![0.0_f32; 5 * 29]);
    }

    #[test]
    fn test_bitmat158_tmac_simd_boundary_matrix() {
        let dims = [
            (1usize, 1usize),
            (2, 3),
            (7, 15),
            (16, 17),
            (31, 32),
            (33, 63),
            (64, 65),
            (127, 128),
            (129, 255),
            (256, 257),
        ];

        for &batch in &[1usize, 3usize] {
            for &(rows, cols) in &dims {
                let dense = DenseMatF32::deterministic_init(rows, cols, 777 + (rows * cols) as u64);
                let bitmat = BitMat158::from_f32_absmean(&dense.data, rows, cols).unwrap();
                let x = make_deterministic_vec(batch * rows, 888 + batch as u64);

                let mut expected = vec![0.0_f32; batch * cols];
                bitmat.matmul_add_only(&x, batch, &mut expected).unwrap();

                let mut actual = vec![99.0_f32; batch * cols];
                bitmat.matmul_tmac_simd(&x, batch, &mut actual).unwrap();

                assert_eq!(actual.len(), batch * cols);
                for (i, &v) in actual.iter().enumerate() {
                    assert!(
                        !v.is_nan(),
                        "NaN at index {i} for dims ({rows}, {cols}), batch {batch}"
                    );
                    assert!(
                        !v.is_infinite(),
                        "Inf at index {i} for dims ({rows}, {cols}), batch {batch}"
                    );
                }

                let norm_sq: f64 = expected.iter().map(|&v| (v as f64) * (v as f64)).sum();
                if norm_sq > 1e-6 {
                    let cos = cosine_similarity(&expected, &actual);
                    assert!(
                        cos >= 0.990,
                        "Cosine similarity {cos} < 0.990 for dims ({rows}, {cols}), batch {batch}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_bitmat158_tmac_simd_extreme_values() {
        // 1. All-zero matrix -> exact zeros
        let rows = 40;
        let cols = 48;
        let batch = 2;
        let zeros = vec![0.0_f32; rows * cols];
        let bitmat_zero = BitMat158::from_f32_absmean(&zeros, rows, cols).unwrap();
        let x = make_deterministic_vec(batch * rows, 123);
        let mut actual_zero = vec![99.0_f32; batch * cols];
        bitmat_zero
            .matmul_tmac_simd(&x, batch, &mut actual_zero)
            .unwrap();
        assert_eq!(actual_zero, vec![0.0_f32; batch * cols]);

        // 2. All-positive (+1 ternary) and all-negative (-1 ternary) on (65, 65) with batch = 2
        let r65 = 65usize;
        let c65 = 65usize;
        let pos_data = vec![1.0_f32; r65 * c65];
        let bitmat_pos = BitMat158::from_f32_absmean(&pos_data, r65, c65).unwrap();
        let x65 = make_deterministic_vec(batch * r65, 456);

        let mut expected_pos = vec![0.0_f32; batch * c65];
        bitmat_pos
            .matmul_add_only(&x65, batch, &mut expected_pos)
            .unwrap();
        let mut actual_pos = vec![0.0_f32; batch * c65];
        bitmat_pos
            .matmul_tmac_simd(&x65, batch, &mut actual_pos)
            .unwrap();

        let cos_pos = cosine_similarity(&expected_pos, &actual_pos);
        assert!(
            cos_pos >= 0.995,
            "Positive matrix cosine similarity {cos_pos} < 0.995"
        );
        for (&e, &a) in expected_pos.iter().zip(actual_pos.iter()) {
            if e.abs() > 1e-4 {
                assert_eq!(
                    e.signum(),
                    a.signum(),
                    "Sign mismatch: expected {e}, actual {a}"
                );
            }
        }

        let neg_data = vec![-1.0_f32; r65 * c65];
        let bitmat_neg = BitMat158::from_f32_absmean(&neg_data, r65, c65).unwrap();
        let mut expected_neg = vec![0.0_f32; batch * c65];
        bitmat_neg
            .matmul_add_only(&x65, batch, &mut expected_neg)
            .unwrap();
        let mut actual_neg = vec![0.0_f32; batch * c65];
        bitmat_neg
            .matmul_tmac_simd(&x65, batch, &mut actual_neg)
            .unwrap();

        let cos_neg = cosine_similarity(&expected_neg, &actual_neg);
        assert!(
            cos_neg >= 0.995,
            "Negative matrix cosine similarity {cos_neg} < 0.995"
        );

        // 3. Very small inputs (1e-5) and large inputs (1e3)
        let dense = DenseMatF32::deterministic_init(r65, c65, 789);
        let bitmat = BitMat158::from_f32_absmean(&dense.data, r65, c65).unwrap();

        for scale_val in &[1e-5_f32, 1e3_f32] {
            let x_scaled: Vec<f32> = x65.iter().map(|&v| v * scale_val).collect();
            let mut expected_s = vec![0.0_f32; batch * c65];
            bitmat
                .matmul_add_only(&x_scaled, batch, &mut expected_s)
                .unwrap();

            let mut actual_s = vec![0.0_f32; batch * c65];
            bitmat
                .matmul_tmac_simd(&x_scaled, batch, &mut actual_s)
                .unwrap();

            for (i, &v) in actual_s.iter().enumerate() {
                assert!(!v.is_nan(), "NaN for scale {scale_val} at index {i}");
                assert!(!v.is_infinite(), "Inf for scale {scale_val} at index {i}");
            }

            let norm_sq: f64 = expected_s.iter().map(|&v| (v as f64) * (v as f64)).sum();
            if norm_sq > 1e-6 {
                let cos_s = cosine_similarity(&expected_s, &actual_s);
                assert!(
                    cos_s >= 0.995,
                    "Cosine similarity {cos_s} < 0.995 for scale {scale_val}"
                );
            }
        }
    }

    #[test]
    fn test_fused_ffn_tmac_simd_parity() {
        for &(dim, hidden, tile_size, batch) in
            &[(256usize, 512usize, 64usize, 8usize), (65, 150, 32, 3)]
        {
            let w1_dense = DenseMatF32::deterministic_init(dim, hidden, 101 + dim as u64);
            let w2_dense = DenseMatF32::deterministic_init(hidden, dim, 202 + hidden as u64);
            let w1 = BitMat158::from_f32_absmean(&w1_dense.data, dim, hidden).unwrap();
            let w2 = BitMat158::from_f32_absmean(&w2_dense.data, hidden, dim).unwrap();

            let kernel = FusedFfnKernel::new(dim, hidden, tile_size, w1, w2).unwrap();
            let x = make_deterministic_vec(batch * dim, 303 + batch as u64);

            let mut scratch = vec![0.0_f32; batch * dim + tile_size];
            let mut exact = vec![0.0_f32; batch * dim];
            kernel.forward(&x, batch, &mut scratch, &mut exact).unwrap();

            let mut tmac = vec![0.0_f32; batch * dim];
            kernel
                .forward_tmac_simd(&x, batch, &mut scratch, &mut tmac)
                .unwrap();

            let cos = cosine_similarity(&exact, &tmac);
            assert!(
                cos >= 0.995,
                "FusedFfnKernel T-MAC SIMD cosine similarity too low for ({dim}, {hidden}, {tile_size}): {cos}"
            );
        }
    }
}
