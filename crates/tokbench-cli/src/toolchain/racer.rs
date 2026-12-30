use super::{
    DEFAULT_RACE_TIMEOUT_SECS, TempWorkDir, TimedRunResult, build_shared_lib, exe_suffix,
    find_c_compiler, native_cpu_flag, resolve_timeout, run_cc, run_command_with_timeout,
    shared_lib_ext,
};
use crate::error::{CliError, CliResult};
use crate::hardware::HardwareProfile;
use crate::kernel::champion::{
    CandidateKernel, ChampionDecision, discover_compatible, pick_or_tie,
};
use crate::kernel::meta::{KernelTier, parse_or_infer_meta};
use crate::kernel::repo::KernelsRepo;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RaceRegimeRaw {
    pub name: String,
    pub median_ratio: f64,
    pub ci95_low: f64,
    pub ci95_high: f64,
    pub peak_a_ns: f64,
    pub peak_b_ns: f64,
    pub p50_a_ns: f64,
    pub p50_b_ns: f64,
    pub wins_b: i32,
    #[serde(default)]
    pub share_b_pct: f64,
    #[serde(default)]
    pub throughput_unit: Option<String>,
    #[serde(default)]
    pub peak_a_throughput: Option<f64>,
    #[serde(default)]
    pub peak_b_throughput: Option<f64>,
    #[serde(default)]
    pub p50_a_throughput: Option<f64>,
    #[serde(default)]
    pub p50_b_throughput: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RaceRunnerRaw {
    pub problem: String,
    pub pairs: i32,
    pub median_ratio: f64,
    pub ci95_low: f64,
    pub ci95_high: f64,
    pub peak_a_ns: f64,
    pub peak_b_ns: f64,
    pub p50_a_ns: f64,
    pub p50_b_ns: f64,
    pub wins_b: i32,
    pub promotion_threshold: f64,
    pub promoted_v2_ok: bool,
    #[serde(default)]
    pub throughput_unit: Option<String>,
    #[serde(default)]
    pub peak_a_throughput: Option<f64>,
    #[serde(default)]
    pub peak_b_throughput: Option<f64>,
    #[serde(default)]
    pub p50_a_throughput: Option<f64>,
    #[serde(default)]
    pub p50_b_throughput: Option<f64>,
    #[serde(default)]
    pub regimes: Vec<RaceRegimeRaw>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RaceRegimeOutput {
    pub name: String,
    pub champion_p50_us: f64,
    pub challenger_p50_us: f64,
    pub champion_peak_us: f64,
    pub challenger_peak_us: f64,
    pub challenger_share_pct: f64,
    pub median_ratio: f64,
    pub ci95_low: f64,
    pub ci95_high: f64,
    pub wins_challenger: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub throughput_unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub champion_p50_throughput: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub challenger_p50_throughput: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub champion_peak_throughput: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub challenger_peak_throughput: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct RaceOutput {
    pub problem: String,
    pub cpu_model: String,
    pub sku_id: String,
    pub champion: String,
    pub challenger: String,
    pub pairs: i32,
    pub champion_p50_ms: f64,
    pub challenger_p50_ms: f64,
    pub champion_peak_ms: f64,
    pub challenger_peak_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub throughput_unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub champion_p50_throughput: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub challenger_p50_throughput: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub champion_peak_throughput: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub challenger_peak_throughput: Option<f64>,
    pub median_ratio: f64,
    pub ci95_low: f64,
    pub ci95_high: f64,
    pub wins_challenger: i32,
    pub promotion_threshold: f64,
    pub promoted: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regimes: Vec<RaceRegimeOutput>,
}

fn round_dp(v: f64, scale: f64) -> f64 {
    (v * scale).round() / scale
}

impl RaceRegimeOutput {
    pub fn from_raw(r: RaceRegimeRaw) -> Self {
        Self {
            name: r.name,
            champion_p50_us: round_dp(r.p50_a_ns / 1e3, 10.0),
            challenger_p50_us: round_dp(r.p50_b_ns / 1e3, 10.0),
            champion_peak_us: round_dp(r.peak_a_ns / 1e3, 10.0),
            challenger_peak_us: round_dp(r.peak_b_ns / 1e3, 10.0),
            challenger_share_pct: round_dp(r.share_b_pct, 10.0),
            median_ratio: r.median_ratio,
            ci95_low: r.ci95_low,
            ci95_high: r.ci95_high,
            wins_challenger: r.wins_b,
            throughput_unit: r.throughput_unit,
            champion_p50_throughput: r.p50_a_throughput.map(|x| round_dp(x, 100.0)),
            challenger_p50_throughput: r.p50_b_throughput.map(|x| round_dp(x, 100.0)),
            champion_peak_throughput: r.peak_a_throughput.map(|x| round_dp(x, 100.0)),
            challenger_peak_throughput: r.peak_b_throughput.map(|x| round_dp(x, 100.0)),
        }
    }
}

impl RaceOutput {
    pub fn from_raw(
        problem: String,
        hw: &HardwareProfile,
        champion: String,
        challenger: String,
        raw: RaceRunnerRaw,
    ) -> Self {
        Self {
            problem,
            cpu_model: hw.cpu_model.clone(),
            sku_id: hw.sku_id.clone(),
            champion,
            challenger,
            pairs: raw.pairs,
            champion_p50_ms: round_dp(raw.p50_a_ns / 1e6, 1000.0),
            challenger_p50_ms: round_dp(raw.p50_b_ns / 1e6, 1000.0),
            champion_peak_ms: round_dp(raw.peak_a_ns / 1e6, 1000.0),
            challenger_peak_ms: round_dp(raw.peak_b_ns / 1e6, 1000.0),
            throughput_unit: raw.throughput_unit,
            champion_p50_throughput: raw.p50_a_throughput.map(|x| round_dp(x, 100.0)),
            challenger_p50_throughput: raw.p50_b_throughput.map(|x| round_dp(x, 100.0)),
            champion_peak_throughput: raw.peak_a_throughput.map(|x| round_dp(x, 100.0)),
            challenger_peak_throughput: raw.peak_b_throughput.map(|x| round_dp(x, 100.0)),
            median_ratio: raw.median_ratio,
            ci95_low: raw.ci95_low,
            ci95_high: raw.ci95_high,
            wins_challenger: raw.wins_b,
            promotion_threshold: raw.promotion_threshold,
            promoted: raw.promoted_v2_ok,
            regimes: raw
                .regimes
                .into_iter()
                .map(RaceRegimeOutput::from_raw)
                .collect(),
        }
    }
}

pub fn ensure_race_runner(repo: &KernelsRepo) -> CliResult<PathBuf> {
    let build_dir = repo.build_dir();
    fs::create_dir_all(&build_dir)
        .map_err(|e| CliError::new(format!("mkdir build/: {e}")))?;
    let runner = build_dir.join(format!("race_runner{}", exe_suffix()));
    let core = repo.core_dir();
    let src = core.join("race_runner.c");
    let deps = [
        src.clone(),
        core.join("tokbench_abi.h"),
        core.join("burst_harness.h"),
        core.join("verifier_common.h"),
    ];

    let needs_rebuild = if !runner.is_file() {
        true
    } else {
        let bin_mtime = fs::metadata(&runner).and_then(|m| m.modified()).ok();
        deps.iter().any(|d| {
            let dm = fs::metadata(d).and_then(|m| m.modified()).ok();
            match (bin_mtime, dm) {
                (Some(b), Some(s)) => s > b,
                _ => true,
            }
        })
    };

    if needs_rebuild {
        let cc = find_c_compiler()?;
        let mut args = vec!["-std=c11".into(), "-O3".into(), native_cpu_flag().into()];
        if cfg!(target_os = "windows") {
            args.push("-D_CRT_SECURE_NO_WARNINGS".into());
        }
        args.extend([
            format!("-I{}", core.display()),
            format!("-I{}", repo.root().display()),
            src.display().to_string(),
        ]);
        if !cfg!(target_os = "windows") {
            args.push("-lm".into());
            args.push("-ldl".into());
        }
        args.extend(["-o".into(), runner.display().to_string()]);

        let out = run_cc(&cc, &args)?;
        if !out.status.success() {
            return Err(CliError::new(format!(
                "failed to build race_runner:\n{}",
                String::from_utf8_lossy(&out.stderr)
            )));
        }
    }
    Ok(runner)
}

fn prepare_lib(
    repo: &KernelsRepo,
    problem: &str,
    input_path: &Path,
    hw: &HardwareProfile,
    tmp_dir: &Path,
    tag: &str,
) -> CliResult<PathBuf> {
    let resolved = repo.resolve_input_path(input_path);
    if !resolved.is_file() {
        return Err(CliError::new(format!(
            "kernel or library `{}` not found",
            input_path.display()
        )));
    }
    let ext = resolved
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "dylib" | "so" | "dll") {
        return Ok(resolved);
    }
    let (inferred_prob, tier) = repo.infer_problem_and_tier(&resolved)?;
    if inferred_prob != problem {
        return Err(CliError::new(format!(
            "`{}` belongs to problem `{inferred_prob}`, not `{problem}`",
            resolved.display()
        )));
    }
    let src = fs::read_to_string(&resolved)
        .map_err(|e| CliError::new(format!("read {}: {e}", resolved.display())))?;
    let meta = parse_or_infer_meta(&resolved, &src, tier);
    let out_lib = tmp_dir.join(format!("{tag}.{}", shared_lib_ext()));
    build_shared_lib(repo, problem, tier, &meta, hw, &resolved, &out_lib)?;
    Ok(out_lib)
}

pub fn run_race_raw(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    problem: &str,
    champion_input: &Path,
    challenger_input: &Path,
    timeout_secs: Option<u64>,
) -> CliResult<RaceRunnerRaw> {
    let runner = ensure_race_runner(repo)?;
    let tmp = TempWorkDir::new("tb_race")?;
    let lib_a = prepare_lib(repo, problem, champion_input, hw, tmp.path(), "champ")?;
    let lib_b = prepare_lib(repo, problem, challenger_input, hw, tmp.path(), "chall")?;

    let timeout = resolve_timeout(timeout_secs, DEFAULT_RACE_TIMEOUT_SECS);
    let mut cmd = Command::new(&runner);
    cmd.arg(problem).arg(&lib_a).arg(&lib_b);
    let out = match run_command_with_timeout(&mut cmd, timeout)? {
        TimedRunResult::Completed(o) => o,
        TimedRunResult::TimedOut {
            timeout,
            stdout,
            stderr,
        } => {
            return Err(CliError::new(format!(
                "race_runner timed out after {}s (likely infinite loop in kernel; process killed; override with `--timeout-secs <N>` or `TOKBENCH_TIMEOUT_SECS`)\n{}{}",
                timeout.as_secs(),
                String::from_utf8_lossy(&stderr),
                String::from_utf8_lossy(&stdout)
            )));
        }
    };
    if !out.status.success() {
        return Err(CliError::new(format!(
            "race_runner failed:\n{}{}",
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        )));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str::<RaceRunnerRaw>(&stdout)
        .map_err(|e| CliError::new(format!("parse race_runner JSON failed: {e}\nraw:\n{stdout}")))
}

/// Resolves the single best champion for `hw`, running a live ABABAB tournament only when tied.
pub fn resolve_champion(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    problem: &str,
    tier_filter: Option<KernelTier>,
    exclude_path: Option<&Path>,
    force_live: bool,
    timeout_secs: Option<u64>,
) -> CliResult<(CandidateKernel, Vec<CandidateKernel>)> {
    let candidates = discover_compatible(repo, problem, tier_filter, hw, exclude_path)?;
    match pick_or_tie(&candidates, force_live)? {
        ChampionDecision::Decided(champ) => Ok((champ, candidates)),
        ChampionDecision::Tied(tied) => {
            let mut best = tied[0].clone();
            for contender in tied.iter().skip(1) {
                let a = repo.root().join(&best.path);
                let b = repo.root().join(&contender.path);
                if let Ok(res) = run_race_raw(repo, hw, problem, &a, &b, timeout_secs) {
                    if res.median_ratio > 1.0 {
                        best = contender.clone();
                    }
                }
            }
            Ok((best, candidates))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::HardwareProfile;

    fn dummy_hw() -> HardwareProfile {
        HardwareProfile {
            os: "macos".into(),
            arch: "arm64".into(),
            vendor: "apple".into(),
            cpu_model: "Apple M3 Pro".into(),
            cpu_id_raw: "test".into(),
            sku_id: "apple_m3_pro_6p6e_arm64".into(),
            microarch_id: "apple_m3_series".into(),
            isa_family_id: "arm64_neon_dotprod_i8mm".into(),
            inheritance_chain: vec!["generic".into()],
            total_cores: 12,
            physical_cores: 12,
            p_cores: 6,
            e_cores: 6,
            cache_line_bytes: 128,
            ram_gb: 36.0,
            caches_kb: Default::default(),
            isa_features: vec!["neon".into()],
        }
    }

    #[test]
    fn legacy_race_runner_json_remains_compatible() {
        let legacy = r#"{
            "problem": "utf8_validate",
            "pairs": 24,
            "median_ratio": 12.5,
            "ci95_low": 12.1,
            "ci95_high": 12.9,
            "peak_a_ns": 5000000.0,
            "peak_b_ns": 400000.0,
            "p50_a_ns": 5100000.0,
            "p50_b_ns": 410000.0,
            "wins_b": 24,
            "promotion_threshold": 1.015,
            "promoted_v2_ok": true,
            "raw_pairs_ns": [[5100000, 410000]]
        }"#;
        let raw: RaceRunnerRaw = serde_json::from_str(legacy).expect("parse legacy JSON");
        assert!(raw.regimes.is_empty());
        assert!(raw.throughput_unit.is_none());

        let out = RaceOutput::from_raw(
            "utf8_validate".into(),
            &dummy_hw(),
            "champ.c".into(),
            "chall.c".into(),
            raw,
        );
        let val = serde_json::to_value(&out).expect("serialize RaceOutput");
        assert!(val.get("regimes").is_none());
        assert!(val.get("throughput_unit").is_none());
        assert_eq!(val["champion_p50_ms"], 5.1);
        assert_eq!(val["challenger_p50_ms"], 0.41);
    }

    #[test]
    fn multi_regime_race_runner_json_populates_breakdown() {
        let multi = r#"{
            "problem": "u32_intersect",
            "pairs": 24,
            "median_ratio": 7.0,
            "ci95_low": 6.5,
            "ci95_high": 7.4,
            "peak_a_ns": 1840000.0,
            "peak_b_ns": 217000.0,
            "p50_a_ns": 1895000.0,
            "p50_b_ns": 270000.0,
            "wins_b": 24,
            "promotion_threshold": 1.015,
            "promoted_v2_ok": true,
            "throughput_unit": "Melems/s",
            "peak_a_throughput": 574.33,
            "peak_b_throughput": 4869.9,
            "p50_a_throughput": 557.66,
            "p50_b_throughput": 3913.96,
            "regimes": [
                {
                    "name": "dense",
                    "median_ratio": 7.2,
                    "ci95_low": 6.9,
                    "ci95_high": 7.5,
                    "peak_a_ns": 540000.0,
                    "peak_b_ns": 69500.0,
                    "p50_a_ns": 560000.0,
                    "p50_b_ns": 78000.0,
                    "wins_b": 24,
                    "share_b_pct": 33.42,
                    "throughput_unit": "Melems/s",
                    "peak_a_throughput": 485.45,
                    "peak_b_throughput": 3771.86,
                    "p50_a_throughput": 468.11,
                    "p50_b_throughput": 3360.82
                }
            ]
        }"#;
        let raw: RaceRunnerRaw = serde_json::from_str(multi).expect("parse multi JSON");
        let out = RaceOutput::from_raw(
            "u32_intersect".into(),
            &dummy_hw(),
            "baseline.c".into(),
            "hybrid.c".into(),
            raw,
        );
        assert_eq!(out.throughput_unit.as_deref(), Some("Melems/s"));
        assert_eq!(out.challenger_peak_throughput, Some(4869.9));
        assert_eq!(out.regimes.len(), 1);
        assert_eq!(out.regimes[0].name, "dense");
        assert_eq!(out.regimes[0].challenger_p50_us, 78.0);
        assert_eq!(out.regimes[0].challenger_peak_us, 69.5);
        assert_eq!(out.regimes[0].challenger_share_pct, 33.4);
        assert_eq!(out.regimes[0].challenger_peak_throughput, Some(3771.86));
    }
}
