# Security Policy

## Supported Versions

Ahsare follows semantic versioning. Security updates are provided for the current active major/minor release series.

| Version | Supported          |
| ------- | ------------------ |
| 2.x     | :white_check_mark: |
| < 2.0   | :x:                |

## Reporting a Vulnerability

If you discover a security vulnerability within the Ahsare workspace (including memory safety issues in `ahsare-matrix` raw SIMD intrinsics, JIT code injection vulnerabilities in `ahsare-jit`, or capability sandbox escapes in runtime/P2P), please report it responsibly.

- **Email**: Security reports can be sent directly to maintainers or disclosed via GitHub Security Advisories private vulnerability reporting.
- **Response Time**: You can expect an initial acknowledgment within 48 hours and a detailed assessment within 7 days.

## Security Scope & Sandboxing Note

Ahsare enforces rigorous safety guarantees across its subsystems:
- **`secret<T>`**: Confidential tensor and token streams are designed with zero-copy cryptographic pinning and memory wiping primitives to prevent side-channel leaks.
- **`uses` Capabilities**: Ahsare runtime modules enforce fine-grained capability tokens restricting network access, file system I/O, and raw memory manipulation.
- **JIT & Bare-Metal Compilation**: JIT code generation and bare-metal C99 emitters sanitize symbolic dimensions and bounds to eliminate buffer overflows and arbitrary code execution vectors.
