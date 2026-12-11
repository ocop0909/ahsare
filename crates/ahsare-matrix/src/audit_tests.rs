//! Audit regression tests: differential SIMD boundary matrix, special values,
//! malformed-struct handling and reference parity for every matrix type.

use crate::*;

/// Sizes used for the boundary matrix (straddle 1/2/16/32/64/pair/block edges).
const SIZES: [usize; 25] = [
    1, 2, 3, 7, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 129, 255, 256, 257, 511, 512, 513,
    1023, 1024, 1025,
];

fn rng(seed: u64) -> impl FnMut() -> f32 {
    let mut s = seed;
    move || next_prng_f32(&mut s)
}

fn ternary(len: usize, seed: u64) -> Vec<i8> {
    let mut r = rng(seed);
    (0..len)
        .map(|_| {
            let v = r();
            if v > 0.33 {
                1
            } else if v < -0.33 {
                -1
            } else {
                0
            }
        })
        .collect()
}

/// Integer-valued activations in `[-63, 63]` whose per-row absmax is exactly 63, so the
/// 7-bit activation quantizer is lossless (`x_scale == 1.0`).
fn int_x(batch: usize, rows: usize, seed: u64) -> Vec<f32> {
    let mut r = rng(seed);
    let mut x: Vec<f32> = (0..batch * rows).map(|_| (r() * 63.0).round()).collect();
    for b in 0..batch {
        x[b * rows] = 63.0;
    }
    x
}

fn float_x(len: usize, seed: u64, mag: f32) -> Vec<f32> {
    let mut r = rng(seed);
    (0..len).map(|_| r() * mag).collect()
}

fn ref_int(w: &[i8], x: &[f32], batch: usize, rows: usize, cols: usize, scale: f32) -> Vec<f32> {
    let mut out = vec![0.0f32; batch * cols];
    for b in 0..batch {
        for c in 0..cols {
            let mut acc = 0i64;
            for r in 0..rows {
                acc += x[b * rows + r] as i64 * w[r * cols + c] as i64;
            }
            out[b * cols + c] = (acc as f32) * scale;
        }
    }
    out
}

fn ref_f64(w: &[i8], x: &[f32], batch: usize, rows: usize, cols: usize, scale: f32) -> Vec<f64> {
    let mut out = vec![0.0f64; batch * cols];
    for b in 0..batch {
        for c in 0..cols {
            let mut acc = 0.0f64;
            for r in 0..rows {
                acc += x[b * rows + r] as f64 * w[r * cols + c] as f64;
            }
            out[b * cols + c] = acc * scale as f64;
        }
    }
    out
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|f| f.to_bits()).collect()
}

fn check_exact(rows: usize, cols: usize, batch: usize, seed: u64) {
    let w = ternary(rows * cols, seed);
    let bm = BitMat158::from_ternary_i8(&w, rows, cols, 0.5).unwrap();
    assert_eq!(bm.packed.len(), bitmat::packed_byte_len(rows, cols));
    for r in 0..rows {
        for c in 0..cols {
            assert_eq!(
                bm.get(r, c),
                w[r * cols + c],
                "get({r},{c}) of {rows}x{cols}"
            );
        }
    }
    let x = int_x(batch, rows, seed ^ 0x55);
    let expected = ref_int(&w, &x, batch, rows, cols, 0.5);
    let mut out = vec![7.0f32; batch * cols];
    bm.matmul_add_only(&x, batch, &mut out).unwrap();
    assert_eq!(
        bits(&out),
        bits(&expected),
        "add_only {rows}x{cols} b{batch}"
    );
    let mut out = vec![7.0f32; batch * cols];
    bm.matmul_tmac_simd(&x, batch, &mut out).unwrap();
    assert_eq!(bits(&out), bits(&expected), "tmac {rows}x{cols} b{batch}");
}

#[test]
fn audit_boundary_matrix_exact_integer_cols_sweep() {
    for &cols in &SIZES {
        for &rows in &[1usize, 2, 3, 5, 33, 64, 65] {
            for &batch in &[1usize, 2, 3] {
                check_exact(rows, cols, batch, (rows * 7919 + cols) as u64);
            }
        }
    }
}

#[test]
fn audit_boundary_matrix_exact_integer_rows_sweep() {
    for &rows in &SIZES {
        for &cols in &[1usize, 2, 3, 15, 31, 33, 64, 65, 129] {
            for &batch in &[1usize, 2, 3] {
                check_exact(rows, cols, batch, (rows * 104_729 + cols) as u64);
            }
        }
    }
}

#[test]
fn audit_boundary_matrix_exact_integer_squares() {
    for &n in &[127usize, 129, 257, 513, 1023, 1025] {
        check_exact(n, n, 3, n as u64);
    }
}

#[test]
fn audit_boundary_matrix_float_tolerance() {
    // add_only vs f64 reference: f32 accumulation error <= 1e-5 * (rows * max|x|) * scale + 1e-6.
    // tmac vs f64 reference: additionally 0.5 * x_scale (activation rounding) per row.
    for &(rows, cols) in &[
        (1usize, 1usize),
        (3, 65),
        (17, 63),
        (65, 129),
        (257, 33),
        (1025, 65),
    ] {
        for &batch in &[1usize, 3] {
            let w = ternary(rows * cols, 11 + rows as u64);
            let scale = 0.37f32;
            let bm = BitMat158::from_ternary_i8(&w, rows, cols, scale).unwrap();
            let x = float_x(batch * rows, 5 + cols as u64, 3.0);
            let reference = ref_f64(&w, &x, batch, rows, cols, scale);

            let mut a = vec![0.0f32; batch * cols];
            bm.matmul_add_only(&x, batch, &mut a).unwrap();
            let mut t = vec![0.0f32; batch * cols];
            bm.matmul_tmac_simd(&x, batch, &mut t).unwrap();

            for b in 0..batch {
                let absmax = x[b * rows..(b + 1) * rows]
                    .iter()
                    .fold(0.0f32, |m, v| m.max(v.abs()));
                let x_scale = absmax / 63.0;
                let tol_a = 1e-5 * rows as f64 * absmax as f64 * scale as f64 + 1e-6;
                let tol_t = tol_a + 0.5 * x_scale as f64 * rows as f64 * scale as f64 * 1.001;
                for c in 0..cols {
                    let i = b * cols + c;
                    assert!(
                        (a[i] as f64 - reference[i]).abs() <= tol_a,
                        "add_only {rows}x{cols} @{i}"
                    );
                    assert!(
                        (t[i] as f64 - reference[i]).abs() <= tol_t,
                        "tmac {rows}x{cols} @{i}"
                    );
                }
            }
        }
    }
}

#[test]
fn audit_i16_accumulator_no_overflow_large_rows() {
    // All +1 / all -1 weights with x == 63 maximise every K-pair LUT entry (|126|).
    // 8193 rows -> 4097 pairs (heap LUT path, > 1024 pairs, many i16 flush chunks).
    for &rows in &[255usize, 257, 2049, 8193] {
        for &sign in &[1i8, -1] {
            let cols = 70;
            let w = vec![sign; rows * cols];
            let bm = BitMat158::from_ternary_i8(&w, rows, cols, 1.0).unwrap();
            for &batch in &[1usize, 2, 3] {
                let x = vec![63.0f32; batch * rows];
                let expected = 63.0 * rows as f32 * sign as f32;
                let mut out = vec![0.0f32; batch * cols];
                bm.matmul_tmac_simd(&x, batch, &mut out).unwrap();
                assert!(
                    out.iter().all(|&v| v == expected),
                    "rows {rows} sign {sign} batch {batch}: {:?}",
                    &out[..3]
                );
                let mut out = vec![0.0f32; batch * cols];
                bm.matmul_add_only(&x, batch, &mut out).unwrap();
                assert!(out.iter().all(|&v| v == expected));
            }
        }
    }
}

#[test]
fn audit_tmac_row_limit_guard() {
    assert!(bitmat::tmac_rows_supported(1 << 20));
    assert!(bitmat::tmac_rows_supported(33_000_000));
    assert!(!bitmat::tmac_rows_supported(34_200_000));
    assert!(!bitmat::tmac_rows_supported(usize::MAX));
}

#[test]
fn audit_all_zero_all_pos_all_neg() {
    for &(rows, cols) in &[(1usize, 1usize), (3, 65), (65, 3), (64, 64), (129, 130)] {
        for &fill in &[0.0f32, 2.5, -2.5] {
            let w = vec![fill; rows * cols];
            let bm = BitMat158::from_f32_absmean(&w, rows, cols).unwrap();
            let sign = if fill > 0.0 {
                1i8
            } else if fill < 0.0 {
                -1
            } else {
                0
            };
            for r in 0..rows {
                for c in 0..cols {
                    assert_eq!(bm.get(r, c), sign);
                }
            }
            let x = int_x(2, rows, 3);
            let expected = ref_int(&vec![sign; rows * cols], &x, 2, rows, cols, bm.scale);
            let mut out = vec![9.0f32; 2 * cols];
            bm.matmul_add_only(&x, 2, &mut out).unwrap();
            assert_eq!(bits(&out), bits(&expected));
            let mut out = vec![9.0f32; 2 * cols];
            bm.matmul_tmac_simd(&x, 2, &mut out).unwrap();
            assert_eq!(bits(&out), bits(&expected));
        }
    }
}

#[test]
fn audit_empty_matrices() {
    for &(rows, cols) in &[(0usize, 0usize), (0, 5), (5, 0), (0, 64), (64, 0)] {
        let bm = BitMat158::from_f32_absmean(&[], rows, cols).unwrap();
        assert!(bm.packed.is_empty());
        let bm2 = BitMat158::from_ternary_i8(&[], rows, cols, 1.0).unwrap();
        assert!(bm2.packed.is_empty());
        for &batch in &[0usize, 1, 3] {
            let x = vec![1.0f32; batch * rows];
            let mut out = vec![9.0f32; batch * cols];
            bm2.matmul_add_only(&x, batch, &mut out).unwrap();
            assert!(out.iter().all(|&v| v == 0.0));
            let mut out = vec![9.0f32; batch * cols];
            bm2.matmul_tmac_simd(&x, batch, &mut out).unwrap();
            assert!(out.iter().all(|&v| v == 0.0));
        }
        let d = DenseMatF32::new(rows, cols, vec![]).unwrap();
        let mut out = vec![9.0f32; 2 * cols];
        d.matmul(&vec![1.0; 2 * rows], 2, &mut out).unwrap();
        assert!(out.iter().all(|&v| v == 0.0));
        let sp = SparseZeroSkipMat::from_threshold(&[], rows, cols, 0.0).unwrap();
        let mut out = vec![9.0f32; 2 * cols];
        sp.matmul_zero_skip(&vec![1.0; 2 * rows], 2, &mut out)
            .unwrap();
        assert!(out.iter().all(|&v| v == 0.0));
        assert_eq!(sp.sparsity_ratio(), 0.0);
    }
}

#[test]
fn audit_checked_size_arithmetic() {
    assert!(matches!(
        BitMat158::from_ternary_i8(&[], usize::MAX, 2, 1.0),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    assert!(matches!(
        BitMat158::from_f32_absmean(&[], usize::MAX / 2 + 1, 2),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    assert!(matches!(
        DenseMatF32::new(usize::MAX, 2, vec![]),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    assert!(matches!(
        DenseMatF32::try_deterministic_init(usize::MAX, 2, 1),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    assert!(matches!(
        DenseMatF32::try_deterministic_init(usize::MAX / 8, 1, 1),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    let ok = DenseMatF32::try_deterministic_init(3, 4, 9).unwrap();
    assert_eq!(ok, DenseMatF32::deterministic_init(3, 4, 9));
    assert!(matches!(
        SparseZeroSkipMat::from_threshold(&[], usize::MAX, 2, 0.0),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    assert!(matches!(
        LowRankMat::new(usize::MAX, 2, 2, vec![], vec![]),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    let bm = BitMat158::from_ternary_i8(&[1], 1, 1, 1.0).unwrap();
    let mut out = [0.0f32; 1];
    assert!(matches!(
        bm.matmul_add_only(&[1.0], usize::MAX, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    assert!(matches!(
        bm.matmul_tmac_simd(&[1.0], usize::MAX, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
}

#[test]
fn audit_quantize_rejects_non_finite_weights() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut w = vec![0.5f32; 12];
        w[7] = bad;
        assert!(
            matches!(
                BitMat158::from_f32_absmean(&w, 3, 4),
                Err(MatrixError::NonFinite(_))
            ),
            "weight {bad}"
        );
        assert!(
            matches!(
                BitMat158::from_ternary_i8(&[1, 0, -1, 1], 2, 2, bad),
                Err(MatrixError::NonFinite(_))
            ),
            "scale {bad}"
        );
    }
}

#[test]
fn audit_quantize_subnormal_weights_use_true_ratio() {
    // absmean ~1.25e-41 is subnormal, so 1/absmean overflows to +inf. The tiny weights
    // (1e-45, ratio ~1e-4) must quantize to 0, only the large one to +1.
    let mut w = vec![1e-45f32; 8];
    w[0] = 1e-40;
    let bm = BitMat158::from_f32_absmean(&w, 1, 8).unwrap();
    assert_eq!(bm.get(0, 0), 1);
    for c in 1..8 {
        assert_eq!(bm.get(0, c), 0, "col {c}");
    }
}

#[test]
fn audit_quantize_huge_weights() {
    let w = vec![f32::MAX, -f32::MAX, f32::MAX / 2.0, 0.0];
    let bm = BitMat158::from_f32_absmean(&w, 2, 2).unwrap();
    assert!(bm.scale.is_finite() && bm.scale > 0.0);
    assert_eq!(bm.get(0, 0), 1);
    assert_eq!(bm.get(0, 1), -1);
    assert_eq!(bm.get(1, 1), 0);
}

#[test]
fn audit_tmac_non_finite_activations_match_exact_path() {
    // NaN / Inf in an activation row must not be silently treated as 0.
    for &(rows, cols, batch) in &[
        (5usize, 70usize, 1usize),
        (9, 33, 2),
        (9, 33, 3),
        (66, 64, 3),
    ] {
        for &bad in &[f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let w = ternary(rows * cols, 21);
            let bm = BitMat158::from_ternary_i8(&w, rows, cols, 0.5).unwrap();
            let mut x = float_x(batch * rows, 4, 1.0);
            x[2] = bad;
            let mut exact = vec![0.0f32; batch * cols];
            bm.matmul_add_only(&x, batch, &mut exact).unwrap();
            let mut tm = vec![0.0f32; batch * cols];
            bm.matmul_tmac_simd(&x, batch, &mut tm).unwrap();
            let class = |v: f32| (v.is_nan(), v.is_infinite());
            for i in 0..exact.len() {
                assert_eq!(
                    class(exact[i]),
                    class(tm[i]),
                    "bad={bad} @{i}: exact {} tmac {}",
                    exact[i],
                    tm[i]
                );
            }
            assert!(
                exact.iter().any(|v| !v.is_finite()),
                "test must actually poison an output"
            );
        }
    }
}

#[test]
fn audit_tmac_tiny_and_huge_activations() {
    let rows = 65;
    let cols = 67;
    let w = ternary(rows * cols, 77);
    let bm = BitMat158::from_ternary_i8(&w, rows, cols, 1.0).unwrap();
    // Subnormal absmax with much smaller entries mixed in: 1/x_scale overflows.
    let mut x = vec![1e-45f32; rows];
    x[0] = 1e-40;
    x[1] = -1e-40;
    // Huge but safe-to-sum magnitudes.
    let huge = float_x(rows, 3, 1e30);
    for (name, x) in [("subnormal", x), ("huge", huge)] {
        let reference = ref_f64(&w, &x, 1, rows, cols, 1.0);
        let absmax = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let tol = 0.5 * (absmax as f64 / 63.0) * rows as f64 * 1.01 + absmax as f64 * 1e-5;
        let mut out = vec![0.0f32; cols];
        bm.matmul_tmac_simd(&x, 1, &mut out).unwrap();
        for c in 0..cols {
            assert!(out[c].is_finite(), "{name} col {c}");
            assert!(
                (out[c] as f64 - reference[c]).abs() <= tol,
                "{name} col {c}: {} vs {}",
                out[c],
                reference[c]
            );
        }
    }
}

#[test]
fn audit_malformed_bitmat_returns_error_not_panic() {
    let mut bm = BitMat158::from_ternary_i8(&ternary(100 * 100, 1), 100, 100, 1.0).unwrap();
    bm.packed.truncate(bm.packed.len() - 1);
    let x = vec![1.0f32; 100];
    let mut out = vec![0.0f32; 100];
    assert!(matches!(
        bm.matmul_add_only(&x, 1, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    assert!(matches!(
        bm.matmul_tmac_simd(&x, 1, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    let lying = BitMat158 {
        rows: 1 << 40,
        cols: 1 << 40,
        scale: 1.0,
        packed: vec![],
    };
    let mut out = vec![0.0f32; 0];
    assert!(lying.matmul_add_only(&[], 0, &mut out).is_err());
}

#[test]
fn audit_malformed_dense_sparse_lowrank_return_error() {
    let mut d = DenseMatF32::new(2, 2, vec![1.0; 4]).unwrap();
    d.data.pop();
    let mut out = vec![0.0f32; 2];
    assert!(matches!(
        d.matmul(&[1.0, 1.0], 1, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));

    let good = SparseZeroSkipMat::from_threshold(&[1.0, 2.0, 3.0, 4.0], 2, 2, 0.0).unwrap();
    let mut out = vec![0.0f32; 2];
    let mut bad = good.clone();
    bad.col_idx[0] = 9;
    assert!(matches!(
        bad.matmul_zero_skip(&[1.0, 1.0], 1, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    let mut bad = good.clone();
    bad.row_ptr = vec![0, 9, 4];
    assert!(matches!(
        bad.matmul_zero_skip(&[1.0, 1.0], 1, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    let mut bad = good.clone();
    bad.row_ptr.pop();
    assert!(matches!(
        bad.matmul_zero_skip(&[1.0, 1.0], 1, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    let mut bad = good.clone();
    bad.values.pop();
    assert!(matches!(
        bad.matmul_zero_skip(&[1.0, 1.0], 1, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    let mut bad = good;
    bad.values.extend([1.0; 8]);
    bad.col_idx.extend([0u16; 8]);
    assert!(bad.sparsity_ratio() >= 0.0);

    let lr = LowRankMat::deterministic_init(4, 4, 2, 1).unwrap();
    let mut bad = lr.clone();
    bad.u.pop();
    let mut scratch = vec![0.0f32; 2];
    let mut out = vec![0.0f32; 4];
    assert!(matches!(
        bad.matmul_factorized(&[1.0; 4], 1, &mut scratch, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    let mut bad = lr;
    bad.v.pop();
    assert!(matches!(
        bad.matmul_factorized(&[1.0; 4], 1, &mut scratch, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
}

#[test]
fn audit_fused_shape_error_reports_w2_cols() {
    let w1 = BitMat158::from_ternary_i8(&[1; 12], 3, 4, 1.0).unwrap();
    let w2 = BitMat158::from_ternary_i8(&[1; 20], 4, 5, 1.0).unwrap();
    match FusedFfnKernel::new(3, 4, 2, w1, w2) {
        Err(MatrixError::DimensionMismatch { found, .. }) => assert_eq!(found, "4x5"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn audit_fused_malformed_weights_return_error() {
    let w1 = BitMat158::from_ternary_i8(&ternary(8 * 16, 1), 8, 16, 1.0).unwrap();
    let w2 = BitMat158::from_ternary_i8(&ternary(16 * 8, 2), 16, 8, 1.0).unwrap();
    let mut k = FusedFfnKernel::new(8, 16, 8, w1, w2).unwrap();
    k.w1.packed.truncate(3);
    let mut scratch = vec![0.0f32; 8 + 8];
    let mut out = vec![0.0f32; 8];
    assert!(matches!(
        k.forward(&[1.0; 8], 1, &mut scratch, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    assert!(matches!(
        k.forward_tmac_simd(&[1.0; 8], 1, &mut scratch, &mut out),
        Err(MatrixError::DimensionMismatch { .. })
    ));
}

fn silu64(x: f64) -> f64 {
    x / (1.0 + (-x).exp())
}

#[allow(clippy::too_many_arguments)]
fn ffn_reference(
    x: &[f32],
    batch: usize,
    dim: usize,
    hidden: usize,
    w1: &[i8],
    s1: f32,
    w2: &[i8],
    s2: f32,
) -> Vec<f64> {
    let mut out = vec![0.0f64; batch * dim];
    for b in 0..batch {
        let row = &x[b * dim..(b + 1) * dim];
        let ms: f64 = row.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / dim as f64;
        let inv = 1.0 / (ms + RMS_NORM_EPS as f64).sqrt();
        let xn: Vec<f64> = row.iter().map(|&v| v as f64 * inv).collect();
        let mut h = vec![0.0f64; hidden];
        for (k, hv) in h.iter_mut().enumerate() {
            let mut acc = 0.0;
            for r in 0..dim {
                acc += xn[r] * w1[r * hidden + k] as f64;
            }
            *hv = silu64(acc * s1 as f64);
        }
        for c in 0..dim {
            let mut acc = 0.0;
            for (k, &hv) in h.iter().enumerate() {
                acc += hv * w2[k * dim + c] as f64;
            }
            out[b * dim + c] = acc * s2 as f64;
        }
    }
    out
}

#[test]
fn audit_fused_ffn_differential_matrix() {
    // (dim, hidden, tile): odd dims/hidden, odd tile, tile > 64, dim > 2048 (chunked LUT path).
    let cases = [
        (1usize, 1usize, 1usize),
        (2, 3, 2),
        (7, 15, 4),
        (33, 65, 32),
        (64, 64, 33),
        (63, 127, 7),
        (65, 129, 64),
        (130, 257, 100),
        (129, 513, 65),
        (2050, 70, 64),
    ];
    for &(dim, hidden, tile) in &cases {
        for &batch in &[1usize, 3, 9] {
            let w1 = ternary(dim * hidden, 100 + dim as u64);
            let w2 = ternary(hidden * dim, 200 + hidden as u64);
            let (s1, s2) = (0.21f32, 0.17f32);
            let k = FusedFfnKernel::new(
                dim,
                hidden,
                tile,
                BitMat158::from_ternary_i8(&w1, dim, hidden, s1).unwrap(),
                BitMat158::from_ternary_i8(&w2, hidden, dim, s2).unwrap(),
            )
            .unwrap();
            let x = float_x(batch * dim, 9 + batch as u64, 2.0);
            let reference = ffn_reference(&x, batch, dim, hidden, &w1, s1, &w2, s2);
            let norm: f64 = reference.iter().map(|v| v * v).sum::<f64>().sqrt();

            let mut scratch = vec![0.0f32; batch * dim + tile];
            let mut exact = vec![0.0f32; batch * dim];
            k.forward(&x, batch, &mut scratch, &mut exact).unwrap();
            let mut tm = vec![0.0f32; batch * dim];
            k.forward_tmac_simd(&x, batch, &mut scratch, &mut tm)
                .unwrap();

            let err = |got: &[f32]| -> f64 {
                got.iter()
                    .zip(&reference)
                    .map(|(&g, &r)| (g as f64 - r).powi(2))
                    .sum::<f64>()
                    .sqrt()
            };
            // f32 add-only path: relative L2 error <= 1e-4 (+ absolute 1e-5).
            assert!(
                err(&exact) <= 1e-4 * norm + 1e-5,
                "forward {dim}x{hidden} t{tile} b{batch}: err {} norm {norm}",
                err(&exact)
            );
            // T-MAC (two 7-bit activation quantizations): relative L2 error <= 6%.
            assert!(
                err(&tm) <= 0.06 * norm + 1e-5,
                "tmac {dim}x{hidden} t{tile} b{batch}: err {} norm {norm}",
                err(&tm)
            );
        }
    }
}

#[test]
fn audit_rms_norm_extreme_values() {
    // Large values: sum of squares overflows f32 but the normalised output must be ~unit RMS.
    let x = [1e30f32, -1e30, 1e30, 1e30];
    let mut out = [0.0f32; 4];
    fused_ffn::rms_norm_row(&x, &mut out);
    for (o, v) in out.iter().zip(x) {
        assert!((o - v.signum()).abs() < 1e-3, "{o}");
    }
    // Zero vector stays zero, finite.
    let mut out = [1.0f32; 3];
    fused_ffn::rms_norm_row(&[0.0; 3], &mut out);
    assert_eq!(out, [0.0; 3]);
    // Empty is a no-op.
    fused_ffn::rms_norm_row(&[], &mut []);
}

#[test]
fn audit_fused_non_finite_input_not_silently_zero() {
    let dim = 8;
    let hidden = 16;
    let k = FusedFfnKernel::new(
        dim,
        hidden,
        8,
        BitMat158::from_ternary_i8(&ternary(dim * hidden, 1), dim, hidden, 1.0).unwrap(),
        BitMat158::from_ternary_i8(&ternary(hidden * dim, 2), hidden, dim, 1.0).unwrap(),
    )
    .unwrap();
    let mut x = float_x(dim, 5, 1.0);
    x[3] = f32::NAN;
    let mut scratch = vec![0.0f32; dim + 8];
    let mut a = vec![0.0f32; dim];
    k.forward(&x, 1, &mut scratch, &mut a).unwrap();
    let mut b = vec![0.0f32; dim];
    k.forward_tmac_simd(&x, 1, &mut scratch, &mut b).unwrap();
    assert!(a.iter().any(|v| v.is_nan()));
    assert_eq!(
        a.iter().map(|v| v.is_nan()).collect::<Vec<_>>(),
        b.iter().map(|v| v.is_nan()).collect::<Vec<_>>()
    );
}

#[test]
fn audit_dense_matches_naive_reference() {
    for &(rows, cols) in &[(1usize, 1usize), (3, 17), (17, 3), (65, 33)] {
        let d = DenseMatF32::deterministic_init(rows, cols, 5);
        let x = float_x(2 * rows, 6, 1.0);
        let mut out = vec![0.0f32; 2 * cols];
        d.matmul(&x, 2, &mut out).unwrap();
        for b in 0..2 {
            for c in 0..cols {
                let mut acc = 0.0f64;
                for r in 0..rows {
                    acc += x[b * rows + r] as f64 * d.data[r * cols + c] as f64;
                }
                assert!((out[b * cols + c] as f64 - acc).abs() < 1e-4);
            }
        }
    }
}

#[test]
fn audit_sparse_threshold_and_2_4_match_naive_reference() {
    for &(rows, cols) in &[(1usize, 1usize), (3, 5), (7, 4), (9, 63), (16, 130)] {
        let w: Vec<f32> = ternary(rows * cols, 31)
            .iter()
            .zip(float_x(rows * cols, 2, 1.0))
            .map(|(&t, f)| t as f32 * (1.0 + f.abs() * 4.0).round())
            .collect();
        let x = int_x(2, rows, 8);

        // threshold: exact integer arithmetic.
        let sp = SparseZeroSkipMat::from_threshold(&w, rows, cols, 1.5).unwrap();
        let masked: Vec<f32> = w
            .iter()
            .map(|&v| if v.abs() > 1.5 { v } else { 0.0 })
            .collect();
        check_sparse(&sp, &masked, &x, rows, cols);

        // 2:4 reference: keep top-2 |w| per 4-chunk (ties: lower index), drop zeros.
        let sp = SparseZeroSkipMat::from_2_4_structured(&w, rows, cols).unwrap();
        let mut masked = vec![0.0f32; rows * cols];
        for r in 0..rows {
            let mut c0 = 0;
            while c0 < cols {
                let end = (c0 + 4).min(cols);
                let mut idx: Vec<usize> = (c0..end).collect();
                idx.sort_by(|&a, &b| {
                    w[r * cols + b]
                        .abs()
                        .total_cmp(&w[r * cols + a].abs())
                        .then(a.cmp(&b))
                });
                for &i in idx.iter().take(2) {
                    masked[r * cols + i] = w[r * cols + i];
                }
                c0 += 4;
            }
        }
        check_sparse(&sp, &masked, &x, rows, cols);
    }
}

fn check_sparse(sp: &SparseZeroSkipMat, masked: &[f32], x: &[f32], rows: usize, cols: usize) {
    let mut out = vec![5.0f32; 2 * cols];
    sp.matmul_zero_skip(x, 2, &mut out).unwrap();
    for b in 0..2 {
        for c in 0..cols {
            let mut acc = 0.0f64;
            for r in 0..rows {
                acc += x[b * rows + r] as f64 * masked[r * cols + c] as f64;
            }
            assert_eq!(out[b * cols + c] as f64, acc, "sparse {rows}x{cols}");
        }
    }
    let nnz = masked.iter().filter(|&&v| v != 0.0).count();
    assert_eq!(sp.values.len(), nnz);
}

#[test]
fn audit_sparse_column_limit_and_nan_weights() {
    // 65536 columns is the maximum representable by u16 indices; the last column must survive.
    let mut w = vec![0.0f32; 65536];
    w[65535] = 3.0;
    let sp = SparseZeroSkipMat::from_threshold(&w, 1, 65536, 0.0).unwrap();
    assert_eq!(sp.col_idx, vec![65535u16]);
    let sp = SparseZeroSkipMat::from_2_4_structured(&w, 1, 65536).unwrap();
    assert_eq!(sp.col_idx, vec![65535u16]);
    assert!(matches!(
        SparseZeroSkipMat::from_threshold(&vec![0.0; 65537], 1, 65537, 0.0),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    // A NaN weight must not be silently dropped by the threshold builder (2:4 keeps it).
    let sp = SparseZeroSkipMat::from_threshold(&[f32::NAN, 1.0], 1, 2, 0.5).unwrap();
    assert_eq!(sp.col_idx, vec![0u16, 1]);
}

#[test]
fn audit_lowrank_matches_naive_reference() {
    for &(rows, cols, rank) in &[(1usize, 1usize, 1usize), (3, 5, 2), (17, 9, 9), (33, 65, 4)] {
        let lr = LowRankMat::deterministic_init(rows, cols, rank, 4).unwrap();
        let x = float_x(2 * rows, 1, 1.0);
        let mut scratch = vec![0.0f32; 2 * rank + 3];
        let mut out = vec![0.0f32; 2 * cols];
        lr.matmul_factorized(&x, 2, &mut scratch, &mut out).unwrap();
        for b in 0..2 {
            for c in 0..cols {
                let mut acc = 0.0f64;
                for r in 0..rows {
                    let mut w = 0.0f64;
                    for k in 0..rank {
                        w += lr.u[r * rank + k] as f64 * lr.v[k * cols + c] as f64;
                    }
                    acc += x[b * rows + r] as f64 * w;
                }
                assert!((out[b * cols + c] as f64 - acc).abs() < 1e-4);
            }
        }
    }
    assert!(LowRankMat::new(2, 2, 3, vec![0.0; 6], vec![0.0; 6]).is_err());
}

#[test]
fn audit_lowrank_truncation_recovers_exactly_low_rank_matrices() {
    // W = A[rows,3] * B[3,cols] has rank 3, so a rank-3 truncation must reproduce it.
    let (rows, cols, rank) = (37usize, 53usize, 3usize);
    let mut next = rng(11);
    let a: Vec<f32> = (0..rows * rank).map(|_| next()).collect();
    let b: Vec<f32> = (0..rank * cols).map(|_| next()).collect();
    let mut w = vec![0.0_f32; rows * cols];
    for r in 0..rows {
        for k in 0..rank {
            for c in 0..cols {
                w[r * cols + c] += a[r * rank + k] * b[k * cols + c];
            }
        }
    }

    let lr = LowRankMat::from_dense_truncated(&w, rows, cols, rank, 1).unwrap();
    assert_eq!((lr.rows, lr.cols, lr.rank), (rows, cols, rank));
    let err = lr.reconstruction_rel_error(&w).unwrap();
    assert!(err < 1e-5, "rank-3 matrix not recovered: rel err {err}");

    // The factorized product applied to activations matches the dense product.
    let batch = 4;
    let x = float_x(batch * rows, 5, 1.0);
    let dense = DenseMatF32::new(rows, cols, w.clone()).unwrap();
    let mut expected = vec![0.0_f32; batch * cols];
    dense.matmul(&x, batch, &mut expected).unwrap();
    let mut scratch = vec![0.0_f32; batch * rank];
    let mut got = vec![0.0_f32; batch * cols];
    lr.matmul_factorized(&x, batch, &mut scratch, &mut got)
        .unwrap();
    for (g, e) in got.iter().zip(&expected) {
        assert!((g - e).abs() < 1e-3, "factorized {g} vs dense {e}");
    }
}

#[test]
fn audit_lowrank_truncation_error_matches_singular_value_tail() {
    // Diagonal matrix: singular values are the diagonal, so the optimal rank-k error is known.
    let n = 12usize;
    let sigma: Vec<f32> = (0..n).map(|i| (n - i) as f32).collect();
    let mut w = vec![0.0_f32; n * n];
    for i in 0..n {
        w[i * n + i] = sigma[i];
    }
    let total: f64 = sigma.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
    let mut previous = f64::INFINITY;
    for rank in 1..=n {
        let lr = LowRankMat::from_dense_truncated(&w, n, n, rank, 3).unwrap();
        let err = lr.reconstruction_rel_error(&w).unwrap();
        let tail: f64 = sigma[rank..]
            .iter()
            .map(|s| f64::from(*s) * f64::from(*s))
            .sum();
        let optimal = (tail / total).sqrt();
        assert!(
            (err - optimal).abs() < 1e-4,
            "rank {rank}: rel err {err}, optimal {optimal}"
        );
        assert!(err <= previous + 1e-9, "error must not grow with rank");
        previous = err;
    }
}

#[test]
fn audit_lowrank_truncation_full_rank_and_degenerate_inputs() {
    // Full rank reproduces an arbitrary matrix.
    let (rows, cols) = (9usize, 6usize);
    let mut next = rng(21);
    let w: Vec<f32> = (0..rows * cols).map(|_| next()).collect();
    let full = LowRankMat::from_dense_truncated(&w, rows, cols, 6, 9).unwrap();
    assert!(full.reconstruction_rel_error(&w).unwrap() < 1e-5);

    // Random (slowly decaying spectrum) matrices keep a large truncation error: the benchmark
    // must report it instead of pretending the factorization is free.
    let partial = LowRankMat::from_dense_truncated(&w, rows, cols, 2, 9).unwrap();
    let partial_err = partial.reconstruction_rel_error(&w).unwrap();
    assert!(
        partial_err > 0.1 && partial_err < 1.0,
        "rel err {partial_err}"
    );

    // The sketch is deterministic for a fixed seed.
    let again = LowRankMat::from_dense_truncated(&w, rows, cols, 2, 9).unwrap();
    assert_eq!(partial, again);

    // All-zero and rank-deficient matrices yield finite factors.
    let zeros = vec![0.0_f32; rows * cols];
    let z = LowRankMat::from_dense_truncated(&zeros, rows, cols, 3, 1).unwrap();
    assert!(z.u.iter().chain(&z.v).all(|v| v.is_finite()));
    assert_eq!(z.reconstruction_rel_error(&zeros).unwrap(), 0.0);
    let mut rank_one = vec![0.0_f32; rows * cols];
    for r in 0..rows {
        for c in 0..cols {
            rank_one[r * cols + c] = (r as f32 + 1.0) * (c as f32 - 2.5);
        }
    }
    let r1 = LowRankMat::from_dense_truncated(&rank_one, rows, cols, 4, 1).unwrap();
    assert!(r1.u.iter().chain(&r1.v).all(|v| v.is_finite()));
    assert!(r1.reconstruction_rel_error(&rank_one).unwrap() < 1e-5);

    // Invalid arguments are errors, not panics.
    assert!(matches!(
        LowRankMat::from_dense_truncated(&w, rows, cols, 0, 1),
        Err(MatrixError::InvalidRank(0))
    ));
    assert!(matches!(
        LowRankMat::from_dense_truncated(&w, rows, cols, 7, 1),
        Err(MatrixError::InvalidRank(7))
    ));
    assert!(matches!(
        LowRankMat::from_dense_truncated(&w[1..], rows, cols, 2, 1),
        Err(MatrixError::DimensionMismatch { .. })
    ));
    let mut with_nan = w.clone();
    with_nan[7] = f32::NAN;
    assert!(matches!(
        LowRankMat::from_dense_truncated(&with_nan, rows, cols, 2, 1),
        Err(MatrixError::NonFinite(_))
    ));
    assert!(matches!(
        full.reconstruction_rel_error(&w[1..]),
        Err(MatrixError::DimensionMismatch { .. })
    ));
}
