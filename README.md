# BenchMaxxing — Platform & CLI (`bmx`)

Web platform, Verification Ladder API (`V0 → V4`), and 2-track Rust single-binary CLI for **[BenchMaxxing](https://github.com/BenchMaxxing-HQ)**.

Companion public kernel registry: [`BenchMaxxing-HQ/kernels`](https://github.com/BenchMaxxing-HQ/kernels)

## Architecture

- **`apps/web`** — Next.js 15 (App Router, TypeScript, Tailwind CSS v4) + Drizzle ORM (PostgreSQL / Neon / Supabase, with automatic local JSON fallback when `DATABASE_URL` is unset):
  - `/` — Global Leaderboard, 5-Axis Silicon X-Ray SVG Radar, `Safe (Rust 0-unsafe)` vs `Systems (C11+SIMD)` Safety Spectrum, geometric-mean `Burst Index`
  - `/cpu/[sku]` — Exact SKU Silicon DNA, 4-level Target Inheritance Chain (`Generic → ISA → Microarch → SKU`), Core-Count Boost Curve (`1T → All-Core`), `V0→V4` Ladder status
  - `/agents` — AI Kernel-Engineering Leaderboard (tracks which LLM/agent holds verified records)
  - `/run/[id]` — Zero-login shareable end-user result cards
  - APIs: `/api/leaderboard`, `/api/desk/next`, `/api/manifest`, `/api/runs`, `/api/ab-vote`, `/api/webhooks/github`
- **`crates/peakbench-cli`** — Rust single-binary 2-track CLI (`bmx`):
  - **End-User Track:** Zero-compiler runner verifying Ed25519 signatures before `dlopen`ing signed `.dylib`/`.so` kernels across all 5 Spec v1.0 problems
  - **AI / Developer Track:** `bmx probe`, `bmx verify`, `bmx race` (`ABABAB` interleaved 24-pair head-to-head), `bmx desk-next`, `bmx keygen`, `bmx sign-manifest`

## Local Development

```bash
# 1. Start Next.js Web Platform (http://localhost:3000)
cd apps/web
pnpm install
pnpm dev

# 2. Build Rust CLI (`bmx`)
cd ../../crates/peakbench-cli
cargo build --release
./target/release/bmx probe
```
