use crate::commands::{dev, distribution, print_json};
use crate::error::{CliError, CliResult};
use crate::hardware::probe_hardware;
use crate::kernel::repo::KernelsRepo;
use crate::toolchain::ablation;
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "tokbench",
    version,
    about = "TokBench — AI-Native CPU Kernel Benchmark & Automated Verification CLI"
)]
pub struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Inspect native Silicon DNA (CPUID/sysctl/MIDR_EL1), caches, canonical ISA flags, and 4-level Target Inheritance Chain
    Probe,

    /// [Agent/Dev] Scaffold a new kernel with canonical filename, hardware-derived `// tokbench-meta:`, and starter code
    New {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Problem ID (e.g. utf8_validate, q4_gemv, lz4_block_decode, varint_decode, u32_intersect)
        problem: String,
        /// Short strategy slug (e.g. neon_unroll64, avx512_vbmi2, swar_fast)
        strategy: String,
        /// Kernel tier: `systems` (C11+SIMD) or `safe` (Safe Rust)
        #[arg(long, default_value = "systems")]
        tier: String,
        /// Target scope: `sku`, `microarch`, `isa`, or `generic`
        #[arg(long)]
        scope: Option<String>,
        /// Comma-separated required canonical ISA features (auto-detected if omitted)
        #[arg(long)]
        requires: Option<String>,
        /// Model name recorded in `// tokbench-meta:` (or env TOKBENCH_MODEL)
        #[arg(long)]
        model: Option<String>,
        /// Seed initial code from `champion` or an existing file path instead of baseline/stub
        #[arg(long)]
        from: Option<String>,
        /// Overwrite existing kernel file if it already exists
        #[arg(long)]
        force: bool,
    },

    /// [Agent/Dev] Validate filename, `// tokbench-meta:`, ISA compatibility, V0 Guard-Page + ASan/UBSan (or Safe Rust), and V1 screening
    Verify {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Path(s) to kernel source file(s) (.c or .rs). Omit (or pass `--all`) to verify all kernels in the repo.
        kernels: Vec<PathBuf>,
        /// Verify every kernel under `problems/*/kernels/`
        #[arg(long)]
        all: bool,
        /// Enforce strict v2 `// tokbench-meta:` (`sku:`/`microarch:`/`isa:`/`generic`, `arch=`, `requires=`)
        #[arg(long)]
        strict_meta: bool,
        /// Static-audit and skip host execution when kernel `arch=` or `requires=` is incompatible with this host
        #[arg(long)]
        skip_incompatible_arch: bool,
        /// Per-binary execution timeout in seconds (default: 60s ASan / 30s opt & Rust; 0 = unlimited; env: TOKBENCH_TIMEOUT_SECS)
        #[arg(long)]
        timeout_secs: Option<u64>,
    },

    /// [Agent/Dev] Show the active champion kernel to beat for your exact CPU (via 4-level inheritance chain)
    Champion {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Problem ID
        problem: String,
        /// Tier filter: `systems` or `safe`
        #[arg(long)]
        tier: Option<String>,
        /// Run live ABABAB tie-breaker if multiple kernels share the highest target specificity
        #[arg(long)]
        live: bool,
        /// Per-race execution timeout in seconds when `--live` runs (default: 120s; 0 = unlimited; env: TOKBENCH_TIMEOUT_SECS)
        #[arg(long)]
        timeout_secs: Option<u64>,
    },

    /// [Agent/Dev] Auto-compile C/Rust kernels and run interleaved 24-pair ABABAB head-to-head race (V2 proof)
    Race {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Challenger kernel path (.c/.rs) OR problem ID when passing `<problem> <challenger>`
        first: String,
        /// Challenger path when `first` is a problem ID (or legacy champion .dylib in 3-arg mode)
        second: Option<PathBuf>,
        /// Legacy challenger .dylib when passing `<problem> <champion.dylib> <challenger.dylib>`
        third: Option<PathBuf>,
        /// Explicit champion source or .dylib to race against (auto-selected for your CPU if omitted)
        #[arg(long)]
        champion: Option<PathBuf>,
        /// Tier filter when auto-selecting champion (`systems` or `safe`)
        #[arg(long)]
        tier: Option<String>,
        /// Execution timeout in seconds for `race_runner` (default: 120s; 0 = unlimited; env: TOKBENCH_TIMEOUT_SECS)
        #[arg(long)]
        timeout_secs: Option<u64>,
    },

    /// [Agent/Dev] Run full PR gate locally (path guard + strict verify + auto-champion ABABAB race)
    CheckPr {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Skip ABABAB benchmark race and only run path-guard + strict V0 verify
        #[arg(long)]
        skip_race: bool,
        /// Per-stage execution timeout in seconds (default: 60s ASan / 30s opt / 120s race; 0 = unlimited; env: TOKBENCH_TIMEOUT_SECS)
        #[arg(long)]
        timeout_secs: Option<u64>,
    },

    /// [Agent/Research] Manage and run non-gating controlled ablations (`problems/<id>/ablations/`)
    Ablation {
        #[command(subcommand)]
        cmd: AblationCommands,
    },

    /// [Maintainer/CI] Generate or drift-check stb-style single-header libraries (`dist/tokbench_*.h`)
    Amalgamate {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Problem IDs to amalgamate (defaults to all problems under `problems/`)
        problems: Vec<String>,
        /// Output directory (defaults to `<kernels_dir>/dist`)
        #[arg(long)]
        out_dir: Option<PathBuf>,
        /// Verify committed headers match freshly generated output byte-for-byte without writing
        #[arg(long)]
        check: bool,
        /// Include untracked local `.c` kernels (default: git-tracked files only when inside a git repo)
        #[arg(long)]
        include_untracked: bool,
    },

    /// [End-User Track] Zero-compiler signed runner across all 5 Spec v1.0 problems + Peak Index
    Run {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        pubkey: Option<PathBuf>,
        #[arg(long)]
        api: Option<String>,
        #[arg(long, default_value = "systems")]
        tier: String,
    },

    /// Generate an Ed25519 signing keypair for CI kernel artifact release
    Keygen {
        #[arg(long, default_value = "./keys")]
        out: PathBuf,
    },

    /// Sign all .dylib/.so entries inside a release_manifest.json with Ed25519
    SignManifest {
        manifest: PathBuf,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        kernels_dir: PathBuf,
    },

    /// [AI Agent Track] Lease next highest-headroom (or auto-split SKU) problem from Desk API
    DeskNext {
        #[arg(long, default_value = "http://127.0.0.1:3000")]
        api: String,
    },

    /// Check for and install the latest SHA-256-verified prebuilt `tokbench` CLI release
    Update {
        /// Only check if a newer release is available without modifying the binary
        #[arg(long)]
        check: bool,
        /// Install a specific release tag or semver (e.g. `cli-v0.1.5` or `0.1.5`)
        #[arg(long)]
        version: Option<String>,
        /// Reinstall even when already on the target/latest version
        #[arg(long)]
        force: bool,
        /// Override destination binary path instead of replacing the running executable
        #[arg(long)]
        install_path: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum AblationCommands {
    /// List available ablations, their variants, and recorded CPU SKUs
    List {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Optional problem ID filter (defaults to all problems)
        problem: Option<String>,
    },

    /// Show full ablation spec, recorded per-SKU results, variant hypotheses, and README notes
    Show {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Problem ID (e.g. u32_intersect)
        problem: String,
        /// Ablation ID (e.g. balanced_simd)
        ablation: String,
    },

    /// Scaffold a new controlled ablation directory (spec.json, README.md, guard-page harness.c, generic__scalar.c)
    Init {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Problem ID (u32_intersect, utf8_validate, varint_decode, q4_gemv, lz4_block_decode)
        problem: String,
        /// Short lowercase ablation topic slug (e.g. skewed_search, ascii_fastpath)
        ablation: String,
        /// Research question this controlled ablation isolates
        #[arg(long)]
        question: Option<String>,
        /// Overwrite existing ablation files if the directory already exists
        #[arg(long)]
        force: bool,
    },

    /// Scaffold a new pure-C11 variant under `problems/<problem>/ablations/<ablation>/variants/`
    New {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Problem ID
        problem: String,
        /// Ablation ID
        ablation: String,
        /// Short lowercase variant slug (e.g. 4u16_prefetch, avx2_4x4)
        variant: String,
        /// Target arch (`arm64`, `x86_64`, or `any` for portable; defaults to host arch)
        #[arg(long)]
        arch: Option<String>,
        /// Comma-separated required ISA features (e.g. `neon`, `avx2`, or `none`)
        #[arg(long)]
        requires: Option<String>,
        /// Short hypothesis describing the variable/paradigm tested by this variant
        #[arg(long)]
        hypothesis: Option<String>,
        /// Seed initial code from an existing variant name (e.g. `4u16_addp`) or file path
        #[arg(long)]
        from: Option<String>,
        /// Overwrite existing variant file if it already exists
        #[arg(long)]
        force: bool,
    },

    /// Run V0 static/symbol audit + ASan/UBSan bit-exact verification on ablation variants
    Verify {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Problem ID
        problem: String,
        /// Ablation ID
        ablation: String,
        /// Comma-separated subset of variant names to verify
        #[arg(long)]
        only: Option<String>,
        /// Static-audit and skip host execution for variants targeting another arch/ISA
        #[arg(long)]
        skip_incompatible_arch: bool,
        /// Per-variant verification timeout in seconds (default: 60s; 0 = unlimited)
        #[arg(long)]
        timeout_secs: Option<u64>,
    },

    /// Audit, compile, and run interleaved comparison across host-compatible ablation variants
    Run {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Problem ID
        problem: String,
        /// Ablation ID
        ablation: String,
        /// Comma-separated subset of variant names to run
        #[arg(long)]
        only: Option<String>,
        /// Upsert this host SKU's measured results into the ablation's `spec.json`
        #[arg(long)]
        record: bool,
        /// Harness execution timeout in seconds (default: 120s; 0 = unlimited)
        #[arg(long)]
        timeout_secs: Option<u64>,
    },
}

pub fn dispatch() -> CliResult<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Commands::Probe => print_json(&probe_hardware()),
        Commands::New {
            kernels_dir,
            problem,
            strategy,
            tier,
            scope,
            requires,
            model,
            from,
            force,
        } => {
            let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
            let hw = probe_hardware();
            let out = dev::run_new(
                &repo,
                &hw,
                dev::NewKernelRequest {
                    problem: &problem,
                    strategy: &strategy,
                    tier: &tier,
                    scope: scope.as_deref(),
                    requires: requires.as_deref(),
                    model: model.as_deref(),
                    from: from.as_deref(),
                    force,
                },
            )?;
            print_json(&out)
        }
        Commands::Verify {
            kernels_dir,
            kernels,
            all,
            strict_meta,
            skip_incompatible_arch,
            timeout_secs,
        } => {
            if all && !kernels.is_empty() {
                return Err(CliError::new(
                    "cannot specify both `--all` and explicit kernel paths",
                ));
            }
            let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
            let hw = probe_hardware();
            if !all && kernels.len() == 1 {
                let out = dev::run_verify(
                    &repo,
                    &hw,
                    &kernels[0],
                    strict_meta,
                    skip_incompatible_arch,
                    timeout_secs,
                )?;
                print_json(&out)?;
                if out.ok {
                    Ok(())
                } else {
                    Err(CliError::new(format!(
                        "verification failed at stage `{}` for `{}`",
                        out.stage, out.kernel
                    )))
                }
            } else {
                let out = dev::run_verify_batch(
                    &repo,
                    &hw,
                    &kernels,
                    strict_meta,
                    skip_incompatible_arch,
                    timeout_secs,
                )?;
                print_json(&out)?;
                if out.ok {
                    Ok(())
                } else {
                    Err(CliError::new(format!(
                        "verification failed for {} of {} kernel(s)",
                        out.failed, out.total
                    )))
                }
            }
        }
        Commands::Champion {
            kernels_dir,
            problem,
            tier,
            live,
            timeout_secs,
        } => {
            let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
            let hw = probe_hardware();
            let out = dev::run_champion(&repo, &hw, &problem, tier.as_deref(), live, timeout_secs)?;
            print_json(&out)
        }
        Commands::Race {
            kernels_dir,
            first,
            second,
            third,
            champion,
            tier,
            timeout_secs,
        } => {
            let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
            let hw = probe_hardware();
            let out = match (second, third) {
                (Some(champ), Some(chall)) => dev::run_race(
                    &repo,
                    &hw,
                    Some(&first),
                    &chall,
                    champion.as_deref().or(Some(champ.as_path())),
                    tier.as_deref(),
                    timeout_secs,
                )?,
                (Some(chall), None) => dev::run_race(
                    &repo,
                    &hw,
                    Some(&first),
                    &chall,
                    champion.as_deref(),
                    tier.as_deref(),
                    timeout_secs,
                )?,
                (None, None) => dev::run_race(
                    &repo,
                    &hw,
                    None,
                    Path::new(&first),
                    champion.as_deref(),
                    tier.as_deref(),
                    timeout_secs,
                )?,
                (None, Some(_)) => unreachable!(),
            };
            print_json(&out)
        }
        Commands::CheckPr {
            kernels_dir,
            skip_race,
            timeout_secs,
        } => {
            let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
            let hw = probe_hardware();
            let out = dev::run_check_pr(&repo, &hw, skip_race, timeout_secs)?;
            print_json(&out)?;
            if out.ok {
                Ok(())
            } else {
                Err(CliError::new("PR check failed (see JSON report above)"))
            }
        }
        Commands::Ablation { cmd } => match cmd {
            AblationCommands::List {
                kernels_dir,
                problem,
            } => {
                let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
                let hw = probe_hardware();
                let out = ablation::run_list(&repo, &hw, problem.as_deref())?;
                print_json(&out)
            }
            AblationCommands::Show {
                kernels_dir,
                problem,
                ablation: abl,
            } => {
                let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
                let hw = probe_hardware();
                let out = ablation::run_show(&repo, &hw, &problem, &abl)?;
                print_json(&out)
            }
            AblationCommands::Init {
                kernels_dir,
                problem,
                ablation: abl,
                question,
                force,
            } => {
                let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
                let out = ablation::run_init(
                    &repo,
                    ablation::InitAblationRequest {
                        problem: &problem,
                        ablation: &abl,
                        question: question.as_deref(),
                        force,
                    },
                )?;
                print_json(&out)
            }
            AblationCommands::New {
                kernels_dir,
                problem,
                ablation: abl,
                variant,
                arch,
                requires,
                hypothesis,
                from,
                force,
            } => {
                let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
                let hw = probe_hardware();
                let out = ablation::run_new(
                    &repo,
                    &hw,
                    ablation::NewAblationVariantRequest {
                        problem: &problem,
                        ablation: &abl,
                        variant: &variant,
                        arch: arch.as_deref(),
                        requires: requires.as_deref(),
                        hypothesis: hypothesis.as_deref(),
                        from: from.as_deref(),
                        force,
                    },
                )?;
                print_json(&out)
            }
            AblationCommands::Verify {
                kernels_dir,
                problem,
                ablation: abl,
                only,
                skip_incompatible_arch,
                timeout_secs,
            } => {
                let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
                let hw = probe_hardware();
                let out = ablation::run_verify(
                    &repo,
                    &hw,
                    &problem,
                    &abl,
                    only.as_deref(),
                    skip_incompatible_arch,
                    timeout_secs,
                )?;
                print_json(&out)?;
                if out.ok {
                    Ok(())
                } else {
                    Err(CliError::new(format!(
                        "ablation verification failed for {} of {} variant(s)",
                        out.failed, out.total
                    )))
                }
            }
            AblationCommands::Run {
                kernels_dir,
                problem,
                ablation: abl,
                only,
                record,
                timeout_secs,
            } => {
                let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
                let hw = probe_hardware();
                let out = ablation::run_ablation(
                    &repo,
                    &hw,
                    &problem,
                    &abl,
                    only.as_deref(),
                    record,
                    timeout_secs,
                )?;
                print_json(&out)
            }
        },
        Commands::Amalgamate {
            kernels_dir,
            problems,
            out_dir,
            check,
            include_untracked,
        } => {
            let repo = KernelsRepo::discover(kernels_dir.as_deref())?;
            let out = dev::run_amalgamate(
                &repo,
                &problems,
                out_dir.as_deref(),
                check,
                include_untracked,
            )?;
            print_json(&out)?;
            if out.ok {
                Ok(())
            } else {
                Err(CliError::new(format!(
                    "amalgamated headers out of sync: {}",
                    out.drifted.join(", ")
                )))
            }
        }
        Commands::Run {
            manifest,
            pubkey,
            api,
            tier,
        } => {
            let hw = probe_hardware();
            distribution::run_end_user(&hw, &manifest, pubkey.as_deref(), api.as_deref(), &tier)
        }
        Commands::Keygen { out } => distribution::run_keygen(&out),
        Commands::SignManifest {
            manifest,
            key,
            kernels_dir,
        } => distribution::run_sign_manifest(&manifest, &key, &kernels_dir),
        Commands::DeskNext { api } => {
            let hw = probe_hardware();
            distribution::run_desk_next(&hw, &api)
        }
        Commands::Update {
            check,
            version,
            force,
            install_path,
        } => {
            let out = distribution::run_update(
                check,
                version.as_deref(),
                force,
                install_path.as_deref(),
            )?;
            print_json(&out)
        }
    }
}
