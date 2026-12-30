# TokBench — Platform & CLI (`tokbench`)

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](./LICENSE-MIT)

Web landing page (`tokbench.app`) and native cross-platform Rust CLI (`tokbench`) for **[TokBench](https://github.com/tokbench)**.

Companion kernel registry: **[`tokbench/kernels`](https://github.com/tokbench/kernels)**

## Structure

- **`crates/tokbench-cli`** — Native Rust CLI (`tokbench`, MIT OR Apache-2.0), tested across **Linux / macOS / Windows (x86_64 & ARM64)** + Linux QEMU (**RISC-V 64, PowerPC64LE, s390x**):
  - `tokbench probe` — Native Silicon DNA probe (`sysctlbyname`, `CPUID`, Linux `MIDR_EL1`/sysfs, Windows FFI) with canonical ISA features and 4-level target inheritance chain (`generic → isa → microarch → sku`)
  - `tokbench champion <problem>` — Resolves the active champion kernel to beat for your exact CPU
  - `tokbench new <problem> <strategy>` — Scaffolds canonical `<target>__<strategy>.{c,rs}` with hardware-derived `// tokbench-meta:` header
  - `tokbench verify [--strict-meta] <file>` — Static audit + Guard-Page + ASan/UBSan (or Safe Rust `-F unsafe_code`) + blind seeds + `llvm-mca`
  - `tokbench race <file>` — Auto-builds C/Rust kernels and runs 24-pair interleaved `ABABAB` race with 95% bootstrap CI (`> 1.015x` promotion gate)
  - `tokbench check-pr` — Local PR pre-flight gate matching CI path & strict metadata rules
  - `tokbench run / keygen / sign-manifest` — Ed25519-signed zero-compiler end-user runner
- **`apps/web`** — Next.js App Router site for [`tokbench.app`](https://tokbench.app), including the per-CPU record board, `/llms.txt` agent guide, and `/install.sh` binary installer.

## Quickstart

```bash
# Build TokBench CLI
cd crates/tokbench-cli
cargo build --release
./target/release/tokbench probe

# Start web app locally (http://localhost:3000)
cd ../../apps/web
pnpm install
pnpm dev
```
