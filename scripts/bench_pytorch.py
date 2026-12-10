#!/usr/bin/env python3
"""
Standalone PyTorch & Tiktoken Benchmark Script for Ahsare v2.0 AI-DSL.

Mirrors batch=8, dim=256, hidden=512, iters=100 (2 warmup iters) FP32 dense FFN
(RMSNorm -> Linear(dim, hidden) -> SiLU -> Linear(hidden, dim)) on CPU using torch,
and computes real tiktoken (cl100k_base) BPE token counts for PyTorch/Triton
reference vs 3-line Ahsare ffn kernel.

Exits cleanly with code 0 and prints clear optional install instructions
if torch or tiktoken are not installed.
"""

import argparse
import time
import sys

def main():
    parser = argparse.ArgumentParser(description="Ahsare PyTorch & Tiktoken Benchmark")
    parser.add_argument("--batch", type=int, default=8, help="Batch size (default: 8)")
    parser.add_argument("--dim", type=int, default=256, help="Input dimension (default: 256)")
    parser.add_argument("--hidden", type=int, default=512, help="Hidden dimension (default: 512)")
    parser.add_argument("--iters", type=int, default=100, help="Benchmark iterations (default: 100)")
    args = parser.parse_args()

    print("=== Ahsare v2.0 PyTorch & Tiktoken Benchmark ===")
    print(f"Configuration: batch={args.batch}, dim={args.dim}, hidden={args.hidden}, iters={args.iters}")

    # Check torch availability
    torch_available = False
    try:
        import torch
        import torch.nn as nn
        import torch.nn.functional as F
        torch_available = True
    except ImportError:
        pass

    # Check tiktoken availability
    tiktoken_available = False
    try:
        import tiktoken
        tiktoken_available = True
    except ImportError:
        pass

    if not torch_available and not tiktoken_available:
        print("\n[INFO] Optional dependencies 'torch' and 'tiktoken' are not installed.")
        print("To run the full benchmark and token savings analysis, install them via:")
        print("    pip install torch tiktoken")
        sys.exit(0)

    if torch_available:
        print("\n--- Running PyTorch FP32 Dense FFN Benchmark ---")
        class DenseFFN(nn.Module):
            def __init__(self, dim, hidden):
                super().__init__()
                self.linear1 = nn.Linear(dim, hidden)
                self.linear2 = nn.Linear(hidden, dim)
                self.eps = 1e-6

            def forward(self, x):
                # RMSNorm
                rms = torch.rsqrt(x.float().pow(2).mean(dim=-1, keepdim=True) + self.eps)
                x_norm = x * rms
                h = F.silu(self.linear1(x_norm))
                return self.linear2(h)

        device = torch.device("cpu")
        model = DenseFFN(args.dim, args.hidden).to(device)
        x = torch.randn(args.batch, args.dim, device=device)

        # Warmup (2 iterations)
        for _ in range(2):
            _ = model(x)

        # Timed iterations
        start_time = time.perf_counter()
        for _ in range(args.iters):
            _ = model(x)
        end_time = time.perf_counter()

        elapsed_us = ((end_time - start_time) / args.iters) * 1_000_000
        print(f"PyTorch FP32 Dense FFN elapsed: {elapsed_us:.2f} µs per iteration (over {args.iters} iters)")
    else:
        print("\n[INFO] PyTorch not installed. Skipping PyTorch tensor benchmark (pip install torch).")

    if tiktoken_available:
        print("\n--- Running Tiktoken BPE Token Savings Analysis ---")
        try:
            enc = tiktoken.get_encoding("cl100k_base")
            pytorch_ref_code = """@triton.jit
def tiled_rmsnorm_ternary_kernel(x_ptr, w1_ptr, out_ptr, stride_xb, stride_w1k, B, D: tl.constexpr, H: tl.constexpr, TILE: tl.constexpr, eps: tl.constexpr):
    row = tl.program_id(0)
    col_block = tl.program_id(1)
    offs_d = tl.arange(0, TILE)
    var = tl.zeros([TILE], dtype=tl.float32)
    for k in range(0, D, TILE):
        mask = (k + offs_d) < D
        x_val = tl.load(x_ptr + row * stride_xb + k + offs_d, mask=mask, other=0.0).to(tl.float32)
        var += x_val * x_val
    inv_rms = tl.rsqrt(tl.sum(var, axis=0) / D + eps)
    acc = tl.zeros([TILE], dtype=tl.float32)
    offs_h = col_block * TILE + tl.arange(0, TILE)
    for k in range(0, D):
        x_norm = tl.load(x_ptr + row * stride_xb + k).to(tl.float32) * inv_rms
        packed = tl.load(w1_ptr + k * stride_w1k + (offs_h // 4), mask=offs_h < H, other=0)
        shift = (offs_h % 4) * 2
        code = (packed >> shift) & 0x03
        w_val = tl.where(code == 1, 1.0, tl.where(code == 2, -1.0, 0.0))
        acc += x_norm * w_val
    silu_out = acc * tl.sigmoid(acc)
    tl.store(out_ptr + row * H + offs_h, silu_out.to(tl.float16), mask=offs_h < H)
"""
            ahsare_code = """@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2"""

            py_tokens = len(enc.encode(pytorch_ref_code))
            ahsare_tokens = len(enc.encode(ahsare_code))
            savings_pct = (1.0 - ahsare_tokens / py_tokens) * 100.0 if py_tokens > 0 else 0.0

            print(f"PyTorch/Triton reference code tokens (cl100k_base): {py_tokens}")
            print(f"Ahsare 3-line FFN code tokens (cl100k_base):       {ahsare_tokens}")
            print(f"Token Savings:                                     {savings_pct:.1f}%")
        except Exception as e:
            print(f"[ERROR] Tiktoken encoding failed: {e}")
    else:
        print("\n[INFO] tiktoken not installed. Skipping token savings analysis (pip install tiktoken).")

    print("\nBenchmark completed successfully.")

if __name__ == "__main__":
    main()
