use crate::error::{CliError, CliResult};
use crate::hardware::HardwareProfile;
use crate::kernel::amalgamate::{
    self, AmalgamateProblemReport, amalgamate_problem,
};
use crate::kernel::champion::CandidateKernel;
use crate::kernel::meta::{
    KernelMeta, KernelTier, TargetScope, canonical_filename, replace_or_prepend_meta_header,
};
use crate::kernel::repo::KernelsRepo;
use crate::kernel::templates::safe_rust_starter;
use crate::toolchain::ablation::{self, AblationVerifyOutput};
use crate::toolchain::racer::{RaceOutput, resolve_champion, run_race_raw};
use crate::toolchain::verifier::{VerifyOutput, verify_kernel};
use serde::Serialize;
use std::collections::BTreeMap;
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

    let meta = KernelMeta::from_hardware(hw, tier, scope, requires_override, model)?;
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

    let (champion, _) = resolve_champion(repo, hw, req.problem, Some(tier), None, false, None)?;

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

#[derive(Debug, Serialize)]
pub struct VerifyBatchOutput {
    pub ok: bool,
    pub host_arch: String,
    pub host_sku: String,
    pub total: usize,
    pub passed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub results: Vec<VerifyOutput>,
}

pub fn run_verify(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    kernel_path: &Path,
    strict_meta: bool,
    skip_incompatible_arch: bool,
    timeout_secs: Option<u64>,
) -> CliResult<VerifyOutput> {
    verify_kernel(
        repo,
        hw,
        kernel_path,
        strict_meta,
        skip_incompatible_arch,
        timeout_secs,
    )
}

pub fn run_verify_batch(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    kernel_paths: &[PathBuf],
    strict_meta: bool,
    skip_incompatible_arch: bool,
    timeout_secs: Option<u64>,
) -> CliResult<VerifyBatchOutput> {
    let targets: Vec<PathBuf> = if kernel_paths.is_empty() {
        let mut all = Vec::new();
        for prob in repo.list_problems() {
            for (path, _) in repo.list_kernel_files(&prob, None)? {
                all.push(path);
            }
        }
        all
    } else {
        kernel_paths.to_vec()
    };

    let mut results = Vec::with_capacity(targets.len());
    let mut passed = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    for kp in &targets {
        let res = verify_kernel(
            repo,
            hw,
            kp,
            strict_meta,
            skip_incompatible_arch,
            timeout_secs,
        )?;
        let tag = if res.skipped {
            skipped += 1;
            "SKIP"
        } else if res.ok {
            passed += 1;
            "PASS"
        } else {
            failed += 1;
            "FAIL"
        };
        eprintln!("[{tag}] {:16} | {:8} | {}", res.problem, res.tier, res.kernel);
        results.push(res);
    }

    Ok(VerifyBatchOutput {
        ok: failed == 0,
        host_arch: hw.arch.clone(),
        host_sku: hw.sku_id.clone(),
        total: results.len(),
        passed,
        skipped,
        failed,
        results,
    })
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
    timeout_secs: Option<u64>,
) -> CliResult<ChampionOutput> {
    let tier = match tier_opt {
        Some(t) => Some(KernelTier::parse(t)?),
        None => Some(KernelTier::Systems),
    };
    let (champion, all_compatible) =
        resolve_champion(repo, hw, problem, tier, None, live, timeout_secs)?;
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
    timeout_secs: Option<u64>,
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
                timeout_secs,
            )?;
            (repo.root().join(&champ.path), champ.path)
        }
    };

    let raw = run_race_raw(
        repo,
        hw,
        &problem,
        &champion_path,
        &resolved_challenger,
        timeout_secs,
    )?;
    let chall_label = repo.relative_slash(&resolved_challenger);

    Ok(RaceOutput::from_raw(
        problem,
        hw,
        champion_label,
        chall_label,
        raw,
    ))
}

/* ---- 5. `tokbench check-pr` ---- */

#[derive(Debug, Serialize)]
pub struct PrKernelCheck {
    pub path: String,
    pub verify: VerifyOutput,
    pub race: Option<RaceOutput>,
}

#[derive(Debug, Serialize)]
struct PrResultEntry<'a> {
    problem: &'a str,
    tier: &'a str,
    path: &'a str,
    kernel: &'a str,
    model: &'a str,
    ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    baseline_ms: Option<f64>,
    champion: &'a str,
    champion_ms: f64,
    median_ratio: f64,
    ci95_low: f64,
    promoted: bool,
}

#[derive(Debug, Serialize)]
struct PrResultPayload<'a> {
    schema_version: u8,
    cpu_model: &'a str,
    sku_id: &'a str,
    arch: &'a str,
    microarch_id: &'a str,
    results: Vec<PrResultEntry<'a>>,
}

#[derive(Debug, Serialize)]
pub struct CheckPrOutput {
    pub ok: bool,
    pub path_guard_errors: Vec<String>,
    pub kernels: Vec<PrKernelCheck>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ablations: Vec<AblationVerifyOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr_result_block: Option<String>,
}

fn format_pr_result_block(hw: &HardwareProfile, checks: &[PrKernelCheck]) -> Option<String> {
    let entries: Vec<PrResultEntry<'_>> = checks
        .iter()
        .filter_map(|c| {
            let race = c.race.as_ref()?;
            if !c.verify.ok {
                return None;
            }
            let baseline_ms = race
                .champion
                .ends_with("/baseline.c")
                .then_some(race.champion_p50_ms);
            Some(PrResultEntry {
                problem: &c.verify.problem,
                tier: &c.verify.tier,
                path: &c.path,
                kernel: &c.verify.kernel,
                model: &c.verify.meta.model,
                ms: race.challenger_p50_ms,
                baseline_ms,
                champion: &race.champion,
                champion_ms: race.champion_p50_ms,
                median_ratio: race.median_ratio,
                ci95_low: race.ci95_low,
                promoted: race.promoted,
            })
        })
        .collect();
    if entries.is_empty() {
        return None;
    }
    let payload = PrResultPayload {
        schema_version: 1,
        cpu_model: &hw.cpu_model,
        sku_id: &hw.sku_id,
        arch: &hw.arch,
        microarch_id: &hw.microarch_id,
        results: entries,
    };
    let json = serde_json::to_string(&payload).ok()?;
    Some(format!("<!-- tokbench-result\n{json}\n-->"))
}

pub fn run_check_pr(
    repo: &KernelsRepo,
    hw: &HardwareProfile,
    skip_race: bool,
    timeout_secs: Option<u64>,
) -> CliResult<CheckPrOutput> {
    let changed = repo.git_changed_files()?;
    if changed.is_empty() {
        return Err(CliError::new(
            "no changed or untracked files found in tokbench-kernels",
        ));
    }

    let mut path_guard_errors = Vec::new();
    let mut kernel_paths = Vec::new();
    let mut ablation_groups: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for rel in changed {
        let full = repo.root().join(&rel);
        match repo.infer_problem_and_tier(&full) {
            Ok((_, KernelTier::Systems)) | Ok((_, KernelTier::Safe)) => {
                kernel_paths.push((rel, full));
            }
            _ => match repo.infer_ablation_variant(&full) {
                Ok((problem, abl, fname)) => {
                    ablation_groups
                        .entry((problem, abl))
                        .or_default()
                        .push(fname);
                }
                Err(_) => {
                    path_guard_errors.push(format!(
                        "Disallowed PR path `{rel}` (untrusted PRs may only add/edit `problems/<id>/kernels/{{systems,safe}}/<name>.{{c,rs}}` or `problems/<id>/ablations/<topic>/variants/<name>.c`)"
                    ));
                }
            },
        }
    }

    let mut checks = Vec::new();
    let mut ablations = Vec::new();
    let mut all_ok = path_guard_errors.is_empty();
    for (rel, full) in kernel_paths {
        let v = verify_kernel(repo, hw, &full, true, false, timeout_secs)?;
        let mut r_opt = None;
        if v.ok && !skip_race {
            let r = run_race(repo, hw, Some(&v.problem), &full, None, None, timeout_secs)?;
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

    for ((problem, abl), files) in ablation_groups {
        let only_csv = files.join(",");
        let av = ablation::run_verify(
            repo,
            hw,
            &problem,
            &abl,
            Some(&only_csv),
            false,
            timeout_secs,
        )?;
        if !av.ok {
            all_ok = false;
        }
        ablations.push(av);
    }

    let pr_result_block = if all_ok && !skip_race {
        format_pr_result_block(hw, &checks)
    } else {
        None
    };

    Ok(CheckPrOutput {
        ok: all_ok,
        path_guard_errors,
        kernels: checks,
        ablations,
        pr_result_block,
    })
}

/* ---- 6. `tokbench amalgamate` ---- */

#[derive(Debug, Serialize)]
pub struct AmalgamateOutput {
    pub ok: bool,
    pub mode: String,
    pub out_dir: String,
    pub tracked_only: bool,
    pub problems: Vec<AmalgamateProblemReport>,
    pub drifted: Vec<String>,
}

pub fn run_amalgamate(
    repo: &KernelsRepo,
    problems: &[String],
    out_dir_opt: Option<&Path>,
    check_only: bool,
    include_untracked: bool,
) -> CliResult<AmalgamateOutput> {
    let target_probs: Vec<String> = if problems.is_empty() {
        repo.list_problems()
    } else {
        for p in problems {
            repo.problem_dir(p)?;
        }
        problems.to_vec()
    };

    let out_dir = amalgamate::resolve_out_dir(repo, out_dir_opt);
    let tracked_only = !include_untracked && repo.git_tracked_files().is_some();

    let mut reports = Vec::with_capacity(target_probs.len());
    let mut drifted = Vec::new();

    for prob in &target_probs {
        let rep = amalgamate_problem(repo, prob, &out_dir, check_only, include_untracked)?;
        if !rep.in_sync {
            drifted.push(rep.output.clone());
        }
        let status = if !rep.in_sync {
            "DRIFT"
        } else if check_only {
            "OK"
        } else {
            "AMALGAMATED"
        };
        eprintln!(
            "[{status}] {:18} -> {} ({} bytes, {} variants)",
            rep.problem,
            rep.output,
            rep.bytes,
            rep.variants.len()
        );
        reports.push(rep);
    }

    Ok(AmalgamateOutput {
        ok: drifted.is_empty(),
        mode: if check_only { "check" } else { "write" }.into(),
        out_dir: repo.relative_slash(&out_dir),
        tracked_only,
        problems: reports,
        drifted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::probe_hardware;

    #[test]
    fn pr_result_block_wraps_valid_json() {
        let hw = probe_hardware();
        let meta = KernelMeta::from_hardware(
            &hw,
            KernelTier::Systems,
            TargetScope::Sku,
            None,
            "gemini-neon".into(),
        )
        .unwrap();
        let checks = vec![PrKernelCheck {
            path: "problems/utf8_validate/kernels/systems/test__fast.c".into(),
            verify: VerifyOutput {
                ok: true,
                skipped: false,
                problem: "utf8_validate".into(),
                tier: "systems".into(),
                kernel: "test__fast.c".into(),
                meta,
                stage: "passed".into(),
                rung: "V0".into(),
                v1: None,
                warnings: Vec::new(),
                errors: Vec::new(),
            },
            race: Some(RaceOutput {
                problem: "utf8_validate".into(),
                cpu_model: hw.cpu_model.clone(),
                sku_id: hw.sku_id.clone(),
                champion: "problems/utf8_validate/kernels/baseline.c".into(),
                challenger: "problems/utf8_validate/kernels/systems/test__fast.c".into(),
                pairs: 24,
                champion_p50_ms: 4.99,
                challenger_p50_ms: 0.16,
                champion_peak_ms: 4.95,
                challenger_peak_ms: 0.15,
                throughput_unit: None,
                champion_p50_throughput: None,
                challenger_p50_throughput: None,
                champion_peak_throughput: None,
                challenger_peak_throughput: None,
                median_ratio: 31.19,
                ci95_low: 30.8,
                ci95_high: 31.5,
                wins_challenger: 24,
                promotion_threshold: 1.02,
                promoted: true,
                regimes: Vec::new(),
            }),
        }];

        let block = format_pr_result_block(&hw, &checks).expect("expected block");
        assert!(block.starts_with("<!-- tokbench-result\n"));
        assert!(block.ends_with("\n-->"));
        let inner = block
            .strip_prefix("<!-- tokbench-result\n")
            .unwrap()
            .strip_suffix("\n-->")
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(inner).unwrap();
        assert_eq!(parsed["schema_version"], 1);
        assert_eq!(parsed["results"][0]["ms"], 0.16);
        assert_eq!(parsed["results"][0]["baseline_ms"], 4.99);
        assert_eq!(parsed["results"][0]["promoted"], true);
    }
}
