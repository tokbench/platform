use crate::error::{CliError, CliResult};
use crate::hardware::HardwareProfile;
use crate::kernel::champion::CandidateKernel;
use crate::kernel::meta::{
    KernelMeta, KernelTier, TargetScope, canonical_filename, replace_or_prepend_meta_header,
};
use crate::kernel::repo::KernelsRepo;
use crate::kernel::templates::safe_rust_starter;
use crate::toolchain::racer::{RaceOutput, resolve_champion, run_race_raw};
use crate::toolchain::verifier::{VerifyOutput, verify_kernel};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

/* ---- 1. `tokbench new` ---- */

pub struct NewKernelRequest<'a> {
    pub problem: &'a str,
    pub strategy: &'a str,
    pub tier: &'a str,
    pub scope: Option<&'a str>,
    pub requires: Option<&'a str>,
    pub model: Option<&'a str>,
    pub author: Option<&'a str>,
    pub from: Option<&'a str>,
    pub force: bool,
}

#[derive(Debug, Serialize)]
pub struct NewKernelOutput {
    pub created: String,
    pub problem: String,
    pub tier: String,
    pub meta_line: String,
    pub meta: KernelMeta,
    pub seeded_from: String,
    pub champion_to_beat: CandidateKernel,
    pub next_steps: Vec<String>,
}

pub fn run_new(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    req: NewKernelRequest<'_>,
) -> CliResult<NewKernelOutput> {
    let pdir = repo.problem_dir(req.problem)?;
    let tier = KernelTier::parse(req.tier)?;
    if tier == KernelTier::Baseline {
        return Err(CliError::new(
            "cannot create a `baseline` kernel; use `--tier systems` or `--tier safe`",
        ));
    }

    let scope = match req.scope {
        Some(s) => TargetScope::parse(s)?,
        None => match tier {
            KernelTier::Systems => TargetScope::Sku,
            KernelTier::Safe | KernelTier::Baseline => TargetScope::Generic,
        },
    };
    let requires_override = req.requires.map(|csv| {
        csv.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
    });
    let model = req
        .model
        .map(String::from)
        .or_else(|| std::env::var("TOKBENCH_MODEL").ok())
        .unwrap_or_else(|| "agent".into());
    let author = req
        .author
        .map(String::from)
        .or_else(|| std::env::var("TOKBENCH_AUTHOR").ok())
        .or_else(|| repo.git_user_name())
        .unwrap_or_else(|| "@local".into());

    let meta = KernelMeta::from_hardware(hw, tier, scope, requires_override, model, author)?;
    let fname = canonical_filename(hw, tier, scope, req.strategy)?;
    let out_dir = pdir.join("kernels").join(tier.as_str());
    fs::create_dir_all(&out_dir)
        .map_err(|e| CliError::new(format!("mkdir {}: {e}", out_dir.display())))?;
    let out_path = out_dir.join(&fname);
    if out_path.exists() && !req.force {
        return Err(CliError::new(format!(
            "kernel `{}` already exists (pass `--force` to overwrite or choose another strategy name)",
            out_path.display()
        )));
    }

    let (champion, _) = resolve_champion(repo, hw, req.problem, Some(tier), None, false)?;

    let (content, seeded_from) = match req.from {
        Some("champion") => {
            let src_path = repo.root().join(&champion.path);
            let raw = fs::read_to_string(&src_path)
                .map_err(|e| CliError::new(format!("read champion {}: {e}", src_path.display())))?;
            (replace_or_prepend_meta_header(&raw, &meta), champion.path.clone())
        }
        Some(custom) => {
            let src_path = if Path::new(custom).is_absolute() {
                PathBuf::from(custom)
            } else {
                repo.root().join(custom)
            };
            let raw = fs::read_to_string(&src_path)
                .map_err(|e| CliError::new(format!("read template {}: {e}", src_path.display())))?;
            (replace_or_prepend_meta_header(&raw, &meta), custom.to_string())
        }
        None => {
            if tier == KernelTier::Systems {
                let base_path = repo.baseline_path(req.problem)?;
                let raw = fs::read_to_string(&base_path)
                    .map_err(|e| CliError::new(format!("read baseline.c: {e}")))?;
                (
                    replace_or_prepend_meta_header(&raw, &meta),
                    format!("problems/{}/kernels/baseline.c", req.problem),
                )
            } else {
                (safe_rust_starter(req.problem, &meta)?, "builtin_safe_starter".into())
            }
        }
    };

    fs::write(&out_path, &content)
        .map_err(|e| CliError::new(format!("write {}: {e}", out_path.display())))?;
    let rel_created = repo.relative_slash(&out_path);

    let next_steps = vec![
        format!("Edit the algorithm body in `{rel_created}` (keep line 1 `// tokbench-meta:` intact)"),
        format!("tokbench verify --strict-meta {rel_created}"),
        format!("tokbench race {rel_created}"),
        "tokbench check-pr".to_string(),
    ];

    Ok(NewKernelOutput {
        created: rel_created,
        problem: req.problem.to_string(),
        tier: tier.as_str().to_string(),
        meta_line: meta.format_header_line(),
        meta,
        seeded_from,
        champion_to_beat: champion,
        next_steps,
    })
}

/* ---- 2. `tokbench verify` ---- */

pub fn run_verify(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    kernel_path: &Path,
    strict_meta: bool,
) -> CliResult<VerifyOutput> {
    verify_kernel(repo, hw, kernel_path, strict_meta)
}

/* ---- 3. `tokbench champion` ---- */

#[derive(Debug, Serialize)]
pub struct ChampionOutput {
    pub problem: String,
    pub cpu_model: String,
    pub sku_id: String,
    pub inheritance_chain: Vec<String>,
    pub champion: CandidateKernel,
    pub all_compatible: Vec<CandidateKernel>,
}

pub fn run_champion(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    problem: &str,
    tier_opt: Option<&str>,
    live: bool,
) -> CliResult<ChampionOutput> {
    let tier = match tier_opt {
        Some(t) => Some(KernelTier::parse(t)?),
        None => Some(KernelTier::Systems),
    };
    let (champion, all_compatible) = resolve_champion(repo, hw, problem, tier, None, live)?;
    Ok(ChampionOutput {
        problem: problem.to_string(),
        cpu_model: hw.cpu_model.clone(),
        sku_id: hw.sku_id.clone(),
        inheritance_chain: hw.inheritance_chain.clone(),
        champion,
        all_compatible,
    })
}

/* ---- 4. `tokbench race` ---- */

pub fn run_race(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    problem_opt: Option<&str>,
    challenger_path: &Path,
    champion_opt: Option<&Path>,
    tier_opt: Option<&str>,
) -> CliResult<RaceOutput> {
    let resolved_challenger = repo.resolve_input_path(challenger_path);
    let (problem, inferred_tier) = match problem_opt {
        Some(p) => {
            repo.problem_dir(p)?;
            let t = repo.infer_problem_and_tier(&resolved_challenger).ok().map(|(_, t)| t);
            (p.to_string(), t)
        }
        None => {
            let (p, t) = repo.infer_problem_and_tier(&resolved_challenger)?;
            (p, Some(t))
        }
    };

    let tier_filter = match tier_opt {
        Some(ts) => Some(KernelTier::parse(ts)?),
        None => inferred_tier.filter(|t| *t != KernelTier::Baseline),
    };

    let (champion_path, champion_label) = match champion_opt {
        Some(c) => {
            let p = repo.resolve_input_path(c);
            let lbl = repo.relative_slash(&p);
            (p, lbl)
        }
        None => {
            let (champ, _) = resolve_champion(
                repo,
                hw,
                &problem,
                tier_filter,
                Some(&resolved_challenger),
                false,
            )?;
            (repo.root().join(&champ.path), champ.path)
        }
    };

    let raw = run_race_raw(repo, hw, &problem, &champion_path, &resolved_challenger)?;
    let chall_label = repo.relative_slash(&resolved_challenger);

    Ok(RaceOutput {
        problem,
        cpu_model: hw.cpu_model.clone(),
        sku_id: hw.sku_id.clone(),
        champion: champion_label,
        challenger: chall_label,
        pairs: raw.pairs,
        champion_p50_ms: ((raw.p50_a_ns / 1e6) * 1000.0).round() / 1000.0,
        challenger_p50_ms: ((raw.p50_b_ns / 1e6) * 1000.0).round() / 1000.0,
        champion_peak_ms: ((raw.peak_a_ns / 1e6) * 1000.0).round() / 1000.0,
        challenger_peak_ms: ((raw.peak_b_ns / 1e6) * 1000.0).round() / 1000.0,
        median_ratio: raw.median_ratio,
        ci95_low: raw.ci95_low,
        ci95_high: raw.ci95_high,
        wins_challenger: raw.wins_b,
        promotion_threshold: raw.promotion_threshold,
        promoted: raw.promoted_v2_ok,
    })
}

/* ---- 5. `tokbench check-pr` ---- */

#[derive(Debug, Serialize)]
pub struct PrKernelCheck {
    pub path: String,
    pub verify: VerifyOutput,
    pub race: Option<RaceOutput>,
}

#[derive(Debug, Serialize)]
pub struct CheckPrOutput {
    pub ok: bool,
    pub path_guard_errors: Vec<String>,
    pub kernels: Vec<PrKernelCheck>,
}

pub fn run_check_pr(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    skip_race: bool,
) -> CliResult<CheckPrOutput> {
    let changed = repo.git_changed_files()?;
    if changed.is_empty() {
        return Err(CliError::new(
            "no changed or untracked files found in tokbench-kernels",
        ));
    }

    let mut path_guard_errors = Vec::new();
    let mut kernel_paths = Vec::new();
    for rel in changed {
        let full = repo.root().join(&rel);
        match repo.infer_problem_and_tier(&full) {
            Ok((_, KernelTier::Systems)) | Ok((_, KernelTier::Safe)) => {
                kernel_paths.push((rel, full));
            }
            _ => {
                path_guard_errors.push(format!(
                    "Disallowed PR path `{rel}` (untrusted PRs may only add/edit `problems/<id>/kernels/{{systems,safe}}/<name>.{{c,rs}}`)"
                ));
            }
        }
    }

    let mut checks = Vec::new();
    let mut all_ok = path_guard_errors.is_empty();
    for (rel, full) in kernel_paths {
        let v = verify_kernel(repo, hw, &full, true)?;
        let mut r_opt = None;
        if v.ok && !skip_race {
            let r = run_race(repo, hw, Some(&v.problem), &full, None, None)?;
            if !r.promoted {
                all_ok = false;
            }
            r_opt = Some(r);
        } else if !v.ok {
            all_ok = false;
        }
        checks.push(PrKernelCheck {
            path: rel,
            verify: v,
            race: r_opt,
        });
    }

    Ok(CheckPrOutput {
        ok: all_ok,
        path_guard_errors,
        kernels: checks,
    })
}
