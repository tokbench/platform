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
    pub median_ratio: f64,
    pub ci95_low: f64,
    pub ci95_high: f64,
    pub wins_challenger: i32,
    pub promotion_threshold: f64,
    pub promoted: bool,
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
