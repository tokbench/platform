use crate::error::{CliError, CliResult};
use crate::hardware::HardwareProfile;
use crate::release::manifest::ReleaseManifest;
use crate::release::updater::{UpdateOptions, UpdateOutput, run_self_update};
use crate::release::{runner, signing};
use std::fs;
use std::path::Path;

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

pub fn run_end_user(
    hw: &HardwareProfile,
    manifest_path: &Path,
    pubkey_path: Option<&Path>,
    api: Option<&str>,
    tier_filter: &str,
) -> CliResult<()> {
    let manifest = ReleaseManifest::load(manifest_path)?;
    let base_dir = manifest_path
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or_else(|| Path::new("."));

    let pub_hex = if let Some(pkp) = pubkey_path {
        Some(
            fs::read_to_string(pkp)
                .map_err(|e| CliError::new(format!("read pubkey: {e}")))?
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
        let Some(art) = manifest.select_artifact(prob, tier_filter) else {
            continue;
        };
        let lib_path = base_dir.join(&art.artifact);
        let bytes = fs::read(&lib_path)
            .map_err(|e| CliError::new(format!("read {}: {e}", lib_path.display())))?;

        let got_sha = signing::sha256_hex(&bytes);
        if got_sha != art.sha256 {
            return Err(CliError::new(format!(
                "SHA-256 mismatch on {}: expected {}, got {}",
                art.artifact, art.sha256, got_sha
            )));
        }
        if let Some(ref phex) = pub_hex {
            let sig = art.ed25519_sig.as_deref().ok_or_else(|| {
                CliError::new(format!("Missing Ed25519 signature for {}", art.artifact))
            })?;
            signing::verify_bytes(&bytes, phex, sig)?;
        }

        let res = runner::run_signed_dylib(prob, &art.tier, &art.kernel_name, &lib_path)?;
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

pub fn run_keygen(out_dir: &Path) -> CliResult<()> {
    let (_, pub_hex) = signing::generate_keypair(out_dir)?;
    println!(
        "{}",
        serde_json::json!({ "out_dir": out_dir, "pubkey_hex": pub_hex })
    );
    Ok(())
}

pub fn run_sign_manifest(manifest_path: &Path, key_path: &Path, kernels_dir: &Path) -> CliResult<()> {
    let priv_hex = fs::read_to_string(key_path)
        .map_err(|e| CliError::new(format!("read key: {e}")))?;
    let pub_path = key_path.with_extension("pub");
    let pub_hex = fs::read_to_string(&pub_path)
        .ok()
        .map(|s| s.trim().to_string());
    let mut m = ReleaseManifest::load(manifest_path)?;
    m.pubkey_hex = pub_hex;
    for art in &mut m.artifacts {
        let bytes = fs::read(kernels_dir.join(&art.artifact))
            .map_err(|e| CliError::new(format!("read {}: {e}", art.artifact)))?;
        art.sha256 = signing::sha256_hex(&bytes);
        art.ed25519_sig = Some(signing::sign_bytes(&bytes, &priv_hex)?);
    }
    m.save(manifest_path)?;
    println!(
        "Signed {} artifacts with Ed25519 -> {}",
        m.artifacts.len(),
        manifest_path.display()
    );
    Ok(())
}

pub fn run_desk_next(hw: &HardwareProfile, api: &str) -> CliResult<()> {
    let url = format!("{}/api/desk/next?sku={}", api.trim_end_matches('/'), hw.sku_id);
    let resp: serde_json::Value = ureq::get(&url)
        .call()
        .map_err(|e| CliError::new(format!("GET {url} failed: {e}")))?
        .into_json()
        .map_err(|e| CliError::new(format!("json parse failed: {e}")))?;
    println!("{}", serde_json::to_string_pretty(&resp).unwrap());
    Ok(())
}

pub fn run_update(
    check_only: bool,
    target_version: Option<&str>,
    force: bool,
    install_path: Option<&Path>,
) -> CliResult<UpdateOutput> {
    run_self_update(UpdateOptions {
        check_only,
        target_version,
        force,
        install_path,
    })
}
