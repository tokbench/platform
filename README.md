# TokBench Platform & CLI (`tokbench`)

[![CLI Cross-Platform Matrix](https://github.com/tokbench/platform/actions/workflows/cli-matrix-test.yml/badge.svg)](https://github.com/tokbench/platform/actions/workflows/cli-matrix-test.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](./LICENSE-MIT)

Native cross-platform Rust CLI (`tokbench`) and Next.js web application for **TokBench**.

- **Live Web Board**: [tokbench.app](https://tokbench.app)
- **Kernel Registry (`Spec v1.0`)**: [`tokbench/kernels`](https://github.com/tokbench/kernels)
- **Prebuilt CLI Releases**: [GitHub Releases (`cli-v*`)](https://github.com/tokbench/platform/releases)

---

## Install `tokbench` CLI

### Prebuilt Binary (Linux / macOS / Windows — `x86_64` & `arm64`)

Downloads the matching archive from GitHub Releases and verifies its SHA-256 checksum against `SHA256SUMS.txt`:

```bash
curl -fsSL https://tokbench.app/install.sh | bash
```

### Build from Source (Rust Edition 2024)

```bash
cd crates/tokbench-cli
cargo build --release --locked
./target/release/tokbench probe
```

---

## CLI Command Reference (`crates/tokbench-cli`)

All subcommands emit structured JSON to `stdout` for both human and autonomous AI agent consumption.

| Command | Purpose |
| :--- | :--- |
| `tokbench probe` | Probes native Silicon DNA (`sysctlbyname`, `CPUID`, Linux `MIDR_EL1`/sysfs, Windows FFI), cache geometry, canonical ISA features, and 4-level target inheritance chain (`generic → isa → microarch → sku`). |
| `tokbench champion <problem>` | Resolves the active champion kernel to beat for your exact host CPU (`--tier systems\|safe`, `--live` for ABABAB tie-break). |
| `tokbench new <problem> <strategy>` | Scaffolds `<target>__<strategy>.{c,rs}` with a hardware-derived line-1 `// tokbench-meta:` header (`--scope`, `--requires`, `--tier`, `--from champion`). |
| `tokbench verify [files...] [--all]` | Runs strict v2 metadata checks, C11/Safe-Rust static anti-cheat audit, object-file binary `symbol_audit` (`llvm-nm`/`nm`), ASan/UBSan + hardware Guard-Page + blind seeds (or `rustc -F unsafe_code`), and `llvm-mca` (`--strict-meta`, `--skip-incompatible-arch`). |
| `tokbench race <file>` | Compiles champion & challenger into shared libraries and runs 24 interleaved `ABABAB` pairs with 95% bootstrap CI (`ci95_low > 1.015x` promotion threshold). |
| `tokbench check-pr` | Local PR pre-flight gate (path guard + strict verify + auto-champion race for kernels, plus V0 + guard-page verify for `ablations/*/variants/*.c`) that outputs the `<!-- tokbench-result ... -->` block for PR descriptions. |
| `tokbench ablation <list\|show\|init\|new\|verify\|run>` | Manages non-gating controlled micro-experiments under `problems/<id>/ablations/` (scaffold new ablations/variants, V0 static/symbol audit, bidirectional guard-page + ASan/UBSan verification, interleaved cross-variant benchmarking, and `--record` per-SKU logging). |
| `tokbench amalgamate [--check]` | Pure-Rust C11 single-header amalgamator & drift checker for `dist/tokbench_*.h`. |
| `tokbench update [--check]` | Self-updates `tokbench` to the latest SHA-256-verified GitHub Release binary. |
| `tokbench run / keygen / sign-manifest` | Zero-compiler Ed25519-signed artifact runner and manifest signing tools for the end-user benchmark track. |

### CLI Architecture (5-Layer Crate Layout)

```text
crates/tokbench-cli/src/
├── main.rs, cli.rs, error.rs        Entrypoint, clap schema, unified error types
├── hardware/                        OS-native CPU/ISA probing (macos, linux, windows, x86, isa)
├── kernel/                          Metadata parser, C/Rust static audit, repo layout, champion resolver, templates
├── toolchain/                       Compiler/rustc driver, V0 + binary symbol verifier, ABABAB racer
├── release/                         Ed25519 manifest verification, signing, zero-compiler runner
└── commands/                        Thin orchestration handlers (`dev`, `distribution`)
```

### CI Cross-Platform Matrix (9 Targets)

Tested automatically in [`.github/workflows/cli-matrix-test.yml`](./.github/workflows/cli-matrix-test.yml):
- **6 Native Targets (unit tests + full E2E `probe` / `champion` / `new` / `verify` / `race` / `check-pr`)**: Linux `x86_64`, Linux `arm64`, macOS `arm64` (`xcode-27`), macOS `x86_64` (`macos-26-intel`), Windows `x86_64`, Windows `arm64`.
- **3 QEMU-Emulated Linux Targets (cross-compiled unit tests + `tokbench probe`)**: `riscv64`, `powerpc64le`, `s390x`.

Tagging `cli-v*` triggers [`.github/workflows/release-cli.yml`](./.github/workflows/release-cli.yml) to build and publish all 6 native release archives + `SHA256SUMS.txt`.

---

## Web App (`apps/web`)

Next.js App Router site serving the live per-CPU record board, `/install.sh` CLI installer, `/llms.txt` agent guide, and `/api/revalidate` cache-invalidation webhook.

### Live Record Board Sync
- [`src/lib/records.ts`](./apps/web/src/lib/records.ts) fetches [`records.json`](https://raw.githubusercontent.com/tokbench/kernels/main/records.json) using Next.js Cache Components (`cacheTag("record-board")`, 5-minute ISR revalidation, built-in static fallback).
- [`src/app/api/revalidate/route.ts`](./apps/web/src/app/api/revalidate/route.ts) exposes `POST /api/revalidate` (protected by `Authorization: Bearer <TOKBENCH_REVALIDATE_SECRET>`) so [`tokbench/kernels`'s `update-board.yml`](https://github.com/tokbench/kernels/blob/main/.github/workflows/update-board.yml) invalidates the board immediately on PR merge.

### Local Development

```bash
cd apps/web
pnpm install
pnpm dev      # http://localhost:3000
pnpm build    # production build verification
```

Optional environment variables:
- `TOKBENCH_RECORDS_URL` — override raw `records.json` URL (defaults to `tokbench/kernels` `main`).
- `TOKBENCH_REVALIDATE_SECRET` — shared Bearer secret enabling `POST /api/revalidate`.

---

## License

Dual-licensed under [MIT](./LICENSE-MIT) or [Apache-2.0](./LICENSE-APACHE).
