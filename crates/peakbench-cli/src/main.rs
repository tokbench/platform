mod hw_probe;
mod native_bench;
mod signing;

use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Parser)]
#[command(name = "bmx", version, about = "BenchMaxxing — AI-Native Self-Driving Burst CPU Benchmark (2-Track CLI)")]
struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Inspect Silicon DNA, caches, ISA flags, and 4-level Target Inheritance Chain
    Probe,
    /// [Dev/AI Track] Verify a Safe (Rust) or Systems (C11) kernel with V0 Guard-Page + V1 screening
    Verify {
        #[arg(long, default_value = "../../../peakbench-kernels")]
        kernels_dir: PathBuf,
        kernel: PathBuf,
    },
    /// [Dev/AI Track] Interleaved ABABAB head-to-head race between two .dylib/.so kernels (V2->V3 proof)
    Race {
        #[arg(long, default_value = "../../../peakbench-kernels")]
        kernels_dir: PathBuf,
        problem: String,
        champion_lib: PathBuf,
        challenger_lib: PathBuf,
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

fn run_end_user(manifest_path: &Path, pubkey_path: Option<&Path>, api: Option<&str>, tier_filter: &str) -> Result<(), String> {
    let hw = hw_probe::probe_hardware();
    let raw = fs::read_to_string(manifest_path).map_err(|e| format!("read manifest: {e}"))?;
    let manifest: ReleaseManifest = serde_json::from_str(&raw).map_err(|e| format!("parse manifest: {e}"))?;
    let base_dir = manifest_path.parent().and_then(|p| p.parent()).unwrap_or_else(|| Path::new("."));

    let pub_hex = if let Some(pkp) = pubkey_path {
        Some(fs::read_to_string(pkp).map_err(|e| format!("read pubkey: {e}"))?.trim().to_string())
    } else {
        manifest.pubkey_hex.clone()
    };

    // Pick best matching artifact per problem for requested tier (last/highest rev in manifest)
    let problems = ["varint_decode", "u32_intersect", "q4_gemv", "utf8_validate", "lz4_block_decode"];
    let mut results = Vec::new();
    let mut log_sum = 0.0f64;
    let mut count = 0usize;

    eprintln!("BenchMaxxing End-User Runner (Zero-Compiler Signed Mode)");
    eprintln!("  Silicon: {} ({})", hw.cpu_model, hw.sku_id);
    eprintln!("  Chain  : {}", hw.inheritance_chain.join(" -> "));
    eprintln!("  Tier   : {tier_filter} | Ed25519 Verify: {}", if pub_hex.is_some() { "ENFORCED" } else { "UNSIGNED-LOCAL" });

    for prob in problems {
        let entry = manifest
            .artifacts
            .iter()
            .find(|a| a.problem == prob && a.tier == tier_filter && a.champion)
            .or_else(|| manifest.artifacts.iter().rev().find(|a| a.problem == prob && a.tier == tier_filter))
            .or_else(|| manifest.artifacts.iter().find(|a| a.problem == prob && a.tier == "baseline"));

        let Some(art) = entry else { continue };
        let lib_path = base_dir.join(&art.artifact);
        let bytes = fs::read(&lib_path).map_err(|e| format!("read {}: {e}", lib_path.display()))?;

        let got_sha = signing::sha256_hex(&bytes);
        if got_sha != art.sha256 {
            return Err(format!("SHA-256 mismatch on {}: expected {}, got {}", art.artifact, art.sha256, got_sha));
        }
        if let Some(ref phex) = pub_hex {
            let sig = art.ed25519_sig.as_deref().ok_or_else(|| format!("Missing Ed25519 signature for {}", art.artifact))?;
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

    let peak_index = if count > 0 { ((log_sum / count as f64).exp() * 1000.0 * 10.0).round() / 10.0 } else { 0.0 };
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
        Commands::Verify { kernels_dir, kernel } => {
            let script = kernels_dir.join("scripts/ci_verify.py");
            let status = Command::new("python3")
                .arg(script)
                .arg(kernel)
                .status()
                .map_err(|e| format!("failed to run ci_verify.py: {e}"))?;
            if status.success() { Ok(()) } else { Err("verification failed".into()) }
        }
        Commands::Race { kernels_dir, problem, champion_lib, challenger_lib } => {
            let runner = kernels_dir.join("build/race_runner");
            if !runner.is_file() {
                let cc_status = Command::new("clang")
                    .args(["-std=c11", "-O3", "-mcpu=native", "-I"])
                    .arg(kernels_dir.join("core"))
                    .arg("-I")
                    .arg(&kernels_dir)
                    .arg(kernels_dir.join("core/race_runner.c"))
                    .args(["-lm", "-ldl", "-o"])
                    .arg(&runner)
                    .status()
                    .map_err(|e| format!("build race_runner: {e}"))?;
                if !cc_status.success() { return Err("failed to build race_runner".into()); }
            }
            let status = Command::new(&runner)
                .args([problem.as_str()])
                .arg(champion_lib)
                .arg(challenger_lib)
                .status()
                .map_err(|e| format!("exec race_runner: {e}"))?;
            if status.success() { Ok(()) } else { Err("race failed".into()) }
        }
        Commands::Run { manifest, pubkey, api, tier } => {
            run_end_user(&manifest, pubkey.as_deref(), api.as_deref(), &tier)
        }
        Commands::Keygen { out } => {
            let (_, pub_hex) = signing::generate_keypair(&out)?;
            println!("{}", serde_json::json!({ "out_dir": out, "pubkey_hex": pub_hex }));
            Ok(())
        }
        Commands::SignManifest { manifest, key, kernels_dir } => {
            let priv_hex = fs::read_to_string(&key).map_err(|e| format!("read key: {e}"))?;
            let pub_path = key.with_extension("pub");
            let pub_hex = fs::read_to_string(&pub_path).ok().map(|s| s.trim().to_string());
            let mut m: ReleaseManifest = serde_json::from_str(
                &fs::read_to_string(&manifest).map_err(|e| format!("read manifest: {e}"))?
            ).map_err(|e| format!("parse manifest: {e}"))?;
            m.pubkey_hex = pub_hex;
            for art in &mut m.artifacts {
                let bytes = fs::read(kernels_dir.join(&art.artifact))
                    .map_err(|e| format!("read {}: {e}", art.artifact))?;
                art.sha256 = signing::sha256_hex(&bytes);
                art.ed25519_sig = Some(signing::sign_bytes(&bytes, &priv_hex)?);
            }
            fs::write(&manifest, serde_json::to_string_pretty(&m).unwrap())
                .map_err(|e| format!("write signed manifest: {e}"))?;
            println!("Signed {} artifacts with Ed25519 -> {}", m.artifacts.len(), manifest.display());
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
