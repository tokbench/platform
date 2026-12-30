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

/// Look up canonical champion kernel(s) for `(hw, problem)` from git-tracked `records.json`.
fn load_records_champions(
    records_path: &Path,
    problem: &str,
    hw: &HardwareProfile,
) -> Vec<(String, String)> {
    let Ok(raw) = fs::read_to_string(records_path) else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let Some(chips) = doc.get("chips").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let hw_name_low = hw.cpu_model.trim().to_ascii_lowercase();
    let matched_chip = chips
        .iter()
        .find(|c| c.get("sku_id").and_then(|s| s.as_str()) == Some(hw.sku_id.as_str()))
        .or_else(|| {
            chips.iter().find(|c| {
                c.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| n.trim().to_ascii_lowercase() == hw_name_low)
                    .unwrap_or(false)
            })
        });
    let Some(chip) = matched_chip else {
        return Vec::new();
    };
    let Some(kernel_file) = chip
        .get("records")
        .and_then(|r| r.get(problem))
        .and_then(|p| p.get("kernel"))
        .and_then(|k| k.as_str())
    else {
        return Vec::new();
    };
    let tier = if kernel_file.ends_with(".rs") {
        "safe"
    } else {
        "systems"
    };
    let stem = Path::new(kernel_file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(kernel_file);
    vec![(tier.to_string(), stem.to_string())]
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
    let records_champs = load_records_champions(&repo.records_path(), problem, hw);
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
        // Prefer canonical git-tracked `records.json` for a tier when present;
        // only fall back to local `build/release_manifest.json` when `records.json` has no entry.
        let has_records_for_tier = records_champs.iter().any(|(t, _)| t == tier.as_str());
        let is_mc = if has_records_for_tier {
            records_champs
                .iter()
                .any(|(t, k)| t == tier.as_str() && k == &kname)
        } else {
            manifest_champs
                .iter()
                .any(|(t, k)| t == tier.as_str() && k == &kname)
        };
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

    #[test]
    fn records_json_overrides_stale_release_manifest() {
        use crate::toolchain::TempWorkDir;
        use std::collections::BTreeMap;

        let tmp = TempWorkDir::new("tb_champ_records").unwrap();
        fs::create_dir_all(tmp.path().join("core")).unwrap();
        fs::write(tmp.path().join("core/tokbench_abi.h"), "// abi\n").unwrap();
        let sys_dir = tmp.path().join("problems/utf8_validate/kernels/systems");
        fs::create_dir_all(&sys_dir).unwrap();
        fs::write(tmp.path().join("problems/utf8_validate/spec.json"), "{}\n").unwrap();
        fs::write(
            sys_dir.join("apple_m3_pro_neon_lookup.c"),
            "// tokbench-meta: target=sku:apple_m3_pro_6p6e_arm64 arch=arm64 requires=neon tier=systems model=m author=tokbench\n",
        )
        .unwrap();
        fs::write(
            sys_dir.join("apple_m3_pro_6p6e_arm64__neon_unroll64.c"),
            "// tokbench-meta: target=sku:apple_m3_pro_6p6e_arm64 arch=arm64 requires=neon tier=systems model=m author=tokbench\n",
        )
        .unwrap();

        // Stale release_manifest.json pointing to the old lookup kernel
        fs::create_dir_all(tmp.path().join("build")).unwrap();
        fs::write(
            tmp.path().join("build/release_manifest.json"),
            r#"{"schema_version":1,"spec_version":"1.0","target_id":"apple_m3_pro","artifacts":[{"problem":"utf8_validate","tier":"systems","kernel":"apple_m3_pro_neon_lookup","filename":"a.dylib","sha256":"0","size_bytes":1,"signature_ed25519":"0","is_champion":true}]}"#,
        )
        .unwrap();

        // Canonical records.json pointing to the new unroll64 champion
        fs::write(
            tmp.path().join("records.json"),
            r#"{"chips":[{"name":"Apple M3 Pro","sku_id":"apple_m3_pro_6p6e_arm64","records":{"utf8_validate":{"ms":0.16,"holder":"TokBench","kernel":"apple_m3_pro_6p6e_arm64__neon_unroll64.c"}}}]}"#,
        )
        .unwrap();

        let hw = HardwareProfile {
            os: "macos".into(),
            arch: "arm64".into(),
            vendor: "apple".into(),
            cpu_model: "Apple M3 Pro".into(),
            cpu_id_raw: "apple:m3_pro".into(),
            sku_id: "apple_m3_pro_6p6e_arm64".into(),
            microarch_id: "apple_m3_series".into(),
            isa_family_id: "arm64_neon".into(),
            inheritance_chain: vec![
                "generic".into(),
                "isa:arm64_neon".into(),
                "microarch:apple_m3_series".into(),
                "sku:apple_m3_pro_6p6e_arm64".into(),
            ],
            total_cores: 12,
            physical_cores: 12,
            p_cores: 6,
            e_cores: 6,
            cache_line_bytes: 128,
            ram_gb: 36.0,
            caches_kb: BTreeMap::new(),
            isa_features: vec!["neon".into()],
        };
        let repo = KernelsRepo::discover(Some(tmp.path())).unwrap();
        let cands = discover_compatible(&repo, "utf8_validate", Some(KernelTier::Systems), &hw, None).unwrap();
        assert!(matches!(
            pick_or_tie(&cands, false).unwrap(),
            ChampionDecision::Decided(c) if c.kernel_name == "apple_m3_pro_6p6e_arm64__neon_unroll64"
        ));
    }
}
