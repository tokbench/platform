use super::meta::{KernelTier, parse_or_infer_meta};
use super::repo::KernelsRepo;
use crate::error::{CliError, CliResult};
use crate::hardware::HardwareProfile;
use crate::release::manifest::ReleaseManifest;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateKernel {
    pub path: String,
    pub kernel_name: String,
    pub tier: String,
    pub target: String,
    pub arch: String,
    pub requires: Vec<String>,
    pub match_rank: u8,
    pub manifest_champion: bool,
}

/// Pure ranking comparator shared across discovery & unit tests.
pub fn rank_candidates(candidates: &mut [CandidateKernel]) {
    candidates.sort_by(|a, b| {
        b.match_rank
            .cmp(&a.match_rank)
            .then_with(|| (b.tier != "baseline").cmp(&(a.tier != "baseline")))
            .then_with(|| b.manifest_champion.cmp(&a.manifest_champion))
            .then_with(|| a.kernel_name.cmp(&b.kernel_name))
    });
}

/// Returns compatible kernels for `hw` sorted from best match (`sku`) down to `generic`/`baseline`.
pub fn discover_compatible(
    repo: &KernelsRepo,
    problem: &str,
    tier_filter: Option<KernelTier>,
    hw: &HardwareProfile,
    exclude_path: Option<&Path>,
) -> CliResult<Vec<CandidateKernel>> {
    let exclude_abs = exclude_path.and_then(|p| KernelsRepo::normalize_path(p).ok());
    let manifest_champs = ReleaseManifest::load(&repo.manifest_path())
        .map(|m| m.champions_for(problem))
        .unwrap_or_default();

    let mut candidates = Vec::new();
    for (fp, tier) in repo.list_kernel_files(problem, tier_filter)? {
        let abs_fp = KernelsRepo::normalize_path(&fp).unwrap_or_else(|_| fp.clone());
        if exclude_abs.as_ref() == Some(&abs_fp) {
            continue;
        }
        let Ok(src) = fs::read_to_string(&abs_fp) else {
            continue;
        };
        let meta = parse_or_infer_meta(&abs_fp, &src, tier);
        if !hw.supports_arch(&meta.arch) || !hw.supports_all_requires(&meta.requires) {
            continue;
        }
        let rank = hw.target_match_rank(&meta.target);
        if rank == 0 {
            continue;
        }
        let kname = abs_fp
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();
        let is_mc = manifest_champs
            .iter()
            .any(|(t, k)| t == tier.as_str() && k == &kname);
        candidates.push(CandidateKernel {
            path: repo.relative_slash(&abs_fp),
            kernel_name: kname,
            tier: tier.as_str().to_string(),
            target: meta.target,
            arch: meta.arch,
            requires: meta.requires,
            match_rank: rank,
            manifest_champion: is_mc,
        });
    }

    rank_candidates(&mut candidates);
    Ok(candidates)
}

/// Identifies the top-rank candidate(s) and decides whether a live ABABAB tie-breaker is needed.
pub enum ChampionDecision {
    Decided(CandidateKernel),
    Tied(Vec<CandidateKernel>),
}

pub fn pick_or_tie(candidates: &[CandidateKernel], force_live: bool) -> CliResult<ChampionDecision> {
    if candidates.is_empty() {
        return Err(CliError::new("no compatible kernels found"));
    }
    let top_rank = candidates[0].match_rank;
    let top_non_base = candidates[0].tier != "baseline";
    let tied: Vec<CandidateKernel> = candidates
        .iter()
        .filter(|c| c.match_rank == top_rank && (c.tier != "baseline") == top_non_base)
        .cloned()
        .collect();

    if tied.len() == 1 {
        return Ok(ChampionDecision::Decided(tied[0].clone()));
    }
    if !force_live {
        let marked: Vec<&CandidateKernel> = tied.iter().filter(|c| c.manifest_champion).collect();
        if marked.len() == 1 {
            return Ok(ChampionDecision::Decided(marked[0].clone()));
        }
    }
    Ok(ChampionDecision::Tied(tied))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(name: &str, tier: &str, rank: u8, manifest_champ: bool) -> CandidateKernel {
        CandidateKernel {
            path: format!("p/{name}.c"),
            kernel_name: name.into(),
            tier: tier.into(),
            target: "sku:test".into(),
            arch: "arm64".into(),
            requires: vec!["neon".into()],
            match_rank: rank,
            manifest_champion: manifest_champ,
        }
    }

    #[test]
    fn ranking_prefers_specificity_then_manifest_champion() {
        let mut list = vec![
            mk("baseline", "baseline", 1, true),
            mk("generic_neon", "systems", 2, false),
            mk("sku_a", "systems", 4, false),
            mk("sku_b", "systems", 4, true),
        ];
        rank_candidates(&mut list);
        assert_eq!(list[0].kernel_name, "sku_b");
        assert!(matches!(
            pick_or_tie(&list, false).unwrap(),
            ChampionDecision::Decided(c) if c.kernel_name == "sku_b"
        ));
        assert!(matches!(
            pick_or_tie(&list, true).unwrap(),
            ChampionDecision::Tied(t) if t.len() == 2
        ));
    }
}
