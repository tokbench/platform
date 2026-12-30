mod hw_probe;
mod kernel_meta;
mod kernel_ops;
mod native_bench;
mod signing;

use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "tokbench",
    version,
    about = "TokBench — AI-Native CPU Kernel Benchmark & Automated Verification CLI"
)]
struct Cli {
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
        /// Target scope: `sku`, `microarch`, `isa`, or `generic` (defaults to `sku` for systems, `generic` for safe)
        #[arg(long)]
        scope: Option<String>,
        /// Comma-separated required canonical ISA features (e.g. `neon,dotprod` or `avx2,bmi2` or `none`); auto-detected if omitted
        #[arg(long)]
        requires: Option<String>,
        /// Model name recorded in `// tokbench-meta:` (or env TOKBENCH_MODEL)
        #[arg(long)]
        model: Option<String>,
        /// Author handle recorded in `// tokbench-meta:` (or env TOKBENCH_AUTHOR / git user.name)
        #[arg(long)]
        author: Option<String>,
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
        /// Path to kernel source file (.c or .rs)
        kernel: PathBuf,
        /// Enforce strict v2 `// tokbench-meta:` (`sku:`/`microarch:`/`isa:`/`generic`, `arch=`, `requires=`)
        #[arg(long)]
        strict_meta: bool,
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
    },

    /// [Agent/Dev] Run full PR gate locally (path guard + strict verify + auto-champion ABABAB race)
    CheckPr {
        #[arg(long)]
        kernels_dir: Option<PathBuf>,
        /// Skip ABABAB benchmark race and only run path-guard + strict V0 verify
        #[arg(long)]
        skip_race: bool,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArtifactEntry {
    problem: String,
    tier: String,
    kernel_name: String,
    source_path: String,
    artifact: String,
    sha256: String,
    #[serde(default)]
    champion: bool,
    #[serde(default)]
    ed25519_sig: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReleaseManifest {
    target: String,
    spec_version: String,
    #[serde(default)]
    pubkey_hex: Option<String>,
    artifacts: Vec<ArtifactEntry>,
}

/* Reference baseline anchors (Apple M3 Pro Rev 0 portable C = 1000.0 index points per axis) */
fn baseline_anchor(problem: &str) -> f64 {
    match problem {
        "varint_decode" => 243.3,
        "u32_intersect" => 548.9,
        "q4_gemv" => 6.13,
        "utf8_validate" => 1.50,
        "lz4_block_decode" => 1.20,
        _ => 100.0,
    }
}

fn run_end_user(
    manifest_path: &Path,
    pubkey_path: Option<&Path>,
    api: Option<&str>,
    tier_filter: &str,
) -> Result<(), String> {
    let hw = hw_probe::probe_hardware();
    let raw = fs::read_to_string(manifest_path).map_err(|e| format!("read manifest: {e}"))?;
    let manifest: ReleaseManifest =
        serde_json::from_str(&raw).map_err(|e| format!("parse manifest: {e}"))?;
    let base_dir = manifest_path
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or_else(|| Path::new("."));

    let pub_hex = if let Some(pkp) = pubkey_path {
        Some(
            fs::read_to_string(pkp)
                .map_err(|e| format!("read pubkey: {e}"))?
                .trim()
                .to_string(),
        )
    } else {
        manifest.pubkey_hex.clone()
    };

    let problems = [
        "varint_decode",
        "u32_intersect",
        "q4_gemv",
        "utf8_validate",
        "lz4_block_decode",
    ];
    let mut results = Vec::new();
    let mut log_sum = 0.0f64;
    let mut count = 0usize;

    eprintln!("TokBench End-User Runner (Zero-Compiler Signed Mode)");
    eprintln!("  Silicon: {} ({})", hw.cpu_model, hw.sku_id);
    eprintln!("  Chain  : {}", hw.inheritance_chain.join(" -> "));
    eprintln!(
        "  Tier   : {tier_filter} | Ed25519 Verify: {}",
        if pub_hex.is_some() {
            "ENFORCED"
        } else {
            "UNSIGNED-LOCAL"
        }
    );

    for prob in problems {
        let entry = manifest
            .artifacts
            .iter()
            .find(|a| a.problem == prob && a.tier == tier_filter && a.champion)
            .or_else(|| {
                manifest
                    .artifacts
                    .iter()
                    .rev()
                    .find(|a| a.problem == prob && a.tier == tier_filter)
            })
            .or_else(|| {
                manifest
                    .artifacts
                    .iter()
                    .find(|a| a.problem == prob && a.tier == "baseline")
            });

        let Some(art) = entry else { continue };
        let lib_path = base_dir.join(&art.artifact);
        let bytes = fs::read(&lib_path).map_err(|e| format!("read {}: {e}", lib_path.display()))?;

        let got_sha = signing::sha256_hex(&bytes);
        if got_sha != art.sha256 {
            return Err(format!(
                "SHA-256 mismatch on {}: expected {}, got {}",
                art.artifact, art.sha256, got_sha
            ));
        }
        if let Some(ref phex) = pub_hex {
            let sig = art
                .ed25519_sig
                .as_deref()
                .ok_or_else(|| format!("Missing Ed25519 signature for {}", art.artifact))?;
            signing::verify_bytes(&bytes, phex, sig)?;
        }

        let res = native_bench::run_signed_dylib(prob, &art.tier, &art.kernel_name, &lib_path)?;
        let norm = (res.score / baseline_anchor(prob)).max(0.01);
        log_sum += norm.ln();
        count += 1;
        eprintln!(
            "  [OK] {:16} | {:7} | {:9.2} {:8} | WakeUp {:4.2}x | CV {:5.2}% | {}",
            res.problem, res.tier, res.score, res.unit, res.ramp_ratio, res.cv_pct, res.kernel_name
        );
        results.push(res);
    }

    let peak_index = if count > 0 {
        ((log_sum / count as f64).exp() * 1000.0 * 10.0).round() / 10.0
    } else {
        0.0
    };
    let payload = serde_json::json!({
        "hardware": hw,
        "tier": tier_filter,
        "signature_verified": pub_hex.is_some(),
        "peak_index": peak_index,
        "results": results,
    });
    println!("{}", serde_json::to_string_pretty(&payload).unwrap());

    if let Some(api_base) = api {
        let url = format!("{}/api/runs", api_base.trim_end_matches('/'));
        match ureq::post(&url).send_json(&payload) {
            Ok(resp) => {
                let body: serde_json::Value = resp.into_json().unwrap_or_default();
                eprintln!("Uploaded run -> {}", body);
            }
            Err(e) => eprintln!("Warning: upload to {url} failed: {e}"),
        }
    }
    Ok(())
}

fn run_cli() -> Result<(), String> {
    let cli = Cli::parse();
    match cli.cmd {
        Commands::Probe => {
            let hw = hw_probe::probe_hardware();
            println!("{}", serde_json::to_string_pretty(&hw).unwrap());
            Ok(())
        }
        Commands::New {
            kernels_dir,
            problem,
            strategy,
            tier,
            scope,
            requires,
            model,
            author,
            from,
            force,
        } => {
            let root = kernel_ops::resolve_kernels_dir(kernels_dir.as_deref())?;
            let out = kernel_ops::cmd_new(
                &root,
                &problem,
                &strategy,
                &tier,
                scope.as_deref(),
                requires.as_deref(),
                model.as_deref(),
                author.as_deref(),
                from.as_deref(),
                force,
            )?;
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            Ok(())
        }
        Commands::Verify {
            kernels_dir,
            kernel,
            strict_meta,
        } => {
            let root = kernel_ops::resolve_kernels_dir(kernels_dir.as_deref())?;
            let out = kernel_ops::cmd_verify(&root, &kernel, strict_meta)?;
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            if out.ok {
                Ok(())
            } else {
                Err(format!(
                    "verification failed at stage `{}` for `{}`",
                    out.stage, out.kernel
                ))
            }
        }
        Commands::Champion {
            kernels_dir,
            problem,
            tier,
            live,
        } => {
            let root = kernel_ops::resolve_kernels_dir(kernels_dir.as_deref())?;
            let out = kernel_ops::cmd_champion(&root, &problem, tier.as_deref(), live)?;
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            Ok(())
        }
        Commands::Race {
            kernels_dir,
            first,
            second,
            third,
            champion,
            tier,
        } => {
            let root = kernel_ops::resolve_kernels_dir(kernels_dir.as_deref())?;
            let out = match (second, third) {
                // Legacy 3-arg: `tokbench race <problem> <champion> <challenger>`
                (Some(champ), Some(chall)) => kernel_ops::cmd_race(
                    &root,
                    Some(&first),
                    &chall,
                    champion.as_deref().or(Some(champ.as_path())),
                    tier.as_deref(),
                )?,
                // 2-arg: `tokbench race <problem> <challenger>` (auto-picks champion unless --champion set)
                (Some(chall), None) => kernel_ops::cmd_race(
                    &root,
                    Some(&first),
                    &chall,
                    champion.as_deref(),
                    tier.as_deref(),
                )?,
                // 1-arg: `tokbench race <challenger>` (infers problem & auto-picks champion)
                (None, None) => kernel_ops::cmd_race(
                    &root,
                    None,
                    Path::new(&first),
                    champion.as_deref(),
                    tier.as_deref(),
                )?,
                (None, Some(_)) => unreachable!(),
            };
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            Ok(())
        }
        Commands::CheckPr {
            kernels_dir,
            skip_race,
        } => {
            let root = kernel_ops::resolve_kernels_dir(kernels_dir.as_deref())?;
            let out = kernel_ops::cmd_check_pr(&root, skip_race)?;
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            if out.ok {
                Ok(())
            } else {
                Err("PR check failed (see JSON report above)".into())
            }
        }
        Commands::Run {
            manifest,
            pubkey,
            api,
            tier,
        } => run_end_user(&manifest, pubkey.as_deref(), api.as_deref(), &tier),
        Commands::Keygen { out } => {
            let (_, pub_hex) = signing::generate_keypair(&out)?;
            println!(
                "{}",
                serde_json::json!({ "out_dir": out, "pubkey_hex": pub_hex })
            );
            Ok(())
        }
        Commands::SignManifest {
            manifest,
            key,
            kernels_dir,
        } => {
            let priv_hex = fs::read_to_string(&key).map_err(|e| format!("read key: {e}"))?;
            let pub_path = key.with_extension("pub");
            let pub_hex = fs::read_to_string(&pub_path)
                .ok()
                .map(|s| s.trim().to_string());
            let mut m: ReleaseManifest = serde_json::from_str(
                &fs::read_to_string(&manifest).map_err(|e| format!("read manifest: {e}"))?,
            )
            .map_err(|e| format!("parse manifest: {e}"))?;
            m.pubkey_hex = pub_hex;
            for art in &mut m.artifacts {
                let bytes = fs::read(kernels_dir.join(&art.artifact))
                    .map_err(|e| format!("read {}: {e}", art.artifact))?;
                art.sha256 = signing::sha256_hex(&bytes);
                art.ed25519_sig = Some(signing::sign_bytes(&bytes, &priv_hex)?);
            }
            fs::write(&manifest, serde_json::to_string_pretty(&m).unwrap())
                .map_err(|e| format!("write signed manifest: {e}"))?;
            println!(
                "Signed {} artifacts with Ed25519 -> {}",
                m.artifacts.len(),
                manifest.display()
            );
            Ok(())
        }
        Commands::DeskNext { api } => {
            let hw = hw_probe::probe_hardware();
            let url = format!("{}/api/desk/next?sku={}", api.trim_end_matches('/'), hw.sku_id);
            let resp: serde_json::Value = ureq::get(&url)
                .call()
                .map_err(|e| format!("GET {url} failed: {e}"))?
                .into_json()
                .map_err(|e| format!("json parse failed: {e}"))?;
            println!("{}", serde_json::to_string_pretty(&resp).unwrap());
            Ok(())
        }
    }
}

fn main() {
    if let Err(err) = run_cli() {
        eprintln!("ERROR: {err}");
        std::process::exit(1);
    }
}
