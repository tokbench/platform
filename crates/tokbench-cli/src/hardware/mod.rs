pub mod isa;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_arch = "x86_64")]
mod x86;

pub use isa::{infer_isa_family, normalize_arch, normalize_isa_feature, slugify};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub os: String,
    pub arch: String,
    pub vendor: String,
    pub cpu_model: String,
    pub cpu_id_raw: String,
    pub sku_id: String,
    pub microarch_id: String,
    pub isa_family_id: String,
    pub inheritance_chain: Vec<String>,
    pub total_cores: u32,
    pub physical_cores: u32,
    pub p_cores: u32,
    pub e_cores: u32,
    pub cache_line_bytes: u32,
    pub ram_gb: f64,
    pub caches_kb: BTreeMap<String, u64>,
    pub isa_features: Vec<String>,
}

impl HardwareProfile {
    pub fn has_feature(&self, feat: &str) -> bool {
        let f = normalize_isa_feature(feat);
        self.isa_features.iter().any(|x| x == &f)
    }

    pub fn supports_arch(&self, arch: &str) -> bool {
        let a = normalize_arch(arch);
        a == "any" || a == self.arch
    }

    pub fn supports_all_requires(&self, requires: &[String]) -> bool {
        requires
            .iter()
            .filter(|r| !r.is_empty() && *r != "none")
            .all(|r| self.has_feature(r))
    }

    /// Returns specificity rank for matching a kernel `target` against this CPU:
    ///   4 = exact sku match | 3 = microarch | 2 = isa family | 1 = generic | 0 = incompatible
    pub fn target_match_rank(&self, target: &str) -> u8 {
        let t = target.trim().to_ascii_lowercase();
        if matches!(t.as_str(), "generic" | "generic_safe" | "portable" | "any") {
            return 1;
        }
        if let Some(rest) = t.strip_prefix("sku:") {
            return if rest == self.sku_id { 4 } else { 0 };
        }
        if let Some(rest) = t.strip_prefix("microarch:") {
            return if rest == self.microarch_id { 3 } else { 0 };
        }
        if let Some(rest) = t.strip_prefix("isa:") {
            return if rest == self.isa_family_id { 2 } else { 0 };
        }
        // Backwards compatibility for legacy unscoped targets (e.g. `apple_m3_pro_arm64`)
        if t == self.sku_id || t == format!("{}_{}", slugify(&self.cpu_model), self.arch) {
            return 4;
        }
        if t == self.microarch_id {
            return 3;
        }
        if t == self.isa_family_id {
            return 2;
        }
        0
    }
}

pub(crate) struct ProbeBuilder {
    pub os: String,
    pub arch: String,
    pub vendor: String,
    pub cpu_model: String,
    pub cpu_id_raw: String,
    pub microarch_id: String,
    pub total_cores: u32,
    pub physical_cores: u32,
    pub p_cores: u32,
    pub e_cores: u32,
    pub cache_line_bytes: u32,
    pub ram_gb: f64,
    pub caches_kb: BTreeMap<String, u64>,
    pub isa_features: Vec<String>,
}

impl ProbeBuilder {
    fn new() -> Self {
        let arch = normalize_arch(std::env::consts::ARCH);
        let cores = std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(1);
        Self {
            os: std::env::consts::OS.to_string(),
            cpu_model: format!("Unknown {arch}"),
            microarch_id: format!("generic_{arch}"),
            arch,
            vendor: "unknown".into(),
            cpu_id_raw: String::new(),
            total_cores: cores,
            physical_cores: cores,
            p_cores: cores,
            e_cores: 0,
            cache_line_bytes: 64,
            ram_gb: 0.0,
            caches_kb: BTreeMap::new(),
            isa_features: Vec::new(),
        }
    }

    fn finish(mut self) -> HardwareProfile {
        self.isa_features = self
            .isa_features
            .into_iter()
            .map(|f| normalize_isa_feature(&f))
            .filter(|f| !f.is_empty())
            .collect();
        self.isa_features.sort();
        self.isa_features.dedup();

        let topo = if self.e_cores > 0 {
            format!("{}p{}e", self.p_cores, self.e_cores)
        } else {
            format!("{}c", self.physical_cores)
        };
        let model_slug = {
            let s = slugify(&self.cpu_model);
            if s.is_empty() || s.starts_with("unknown_") {
                self.microarch_id.clone()
            } else {
                s
            }
        };
        let sku_id = format!("{model_slug}_{topo}_{}", self.arch);
        let isa_family_id = infer_isa_family(&self.arch, &self.isa_features);
        let inheritance_chain = vec![
            "generic".into(),
            format!("isa:{isa_family_id}"),
            format!("microarch:{}", self.microarch_id),
            format!("sku:{sku_id}"),
        ];

        HardwareProfile {
            os: self.os,
            arch: self.arch,
            vendor: self.vendor,
            cpu_model: self.cpu_model,
            cpu_id_raw: self.cpu_id_raw,
            sku_id,
            microarch_id: self.microarch_id,
            isa_family_id,
            inheritance_chain,
            total_cores: self.total_cores,
            physical_cores: self.physical_cores,
            p_cores: self.p_cores,
            e_cores: self.e_cores,
            cache_line_bytes: self.cache_line_bytes,
            ram_gb: self.ram_gb,
            caches_kb: self.caches_kb,
            isa_features: self.isa_features,
        }
    }
}

#[cfg(target_arch = "aarch64")]
fn detect_aarch64_isa_features() -> Vec<String> {
    let checks: &[(&str, bool)] = &[
        ("neon", std::arch::is_aarch64_feature_detected!("neon")),
        ("fp16", std::arch::is_aarch64_feature_detected!("fp16")),
        ("dotprod", std::arch::is_aarch64_feature_detected!("dotprod")),
        ("i8mm", std::arch::is_aarch64_feature_detected!("i8mm")),
        ("bf16", std::arch::is_aarch64_feature_detected!("bf16")),
        ("sve", std::arch::is_aarch64_feature_detected!("sve")),
        ("sve2", std::arch::is_aarch64_feature_detected!("sve2")),
        ("crc32", std::arch::is_aarch64_feature_detected!("crc")),
        ("aes", std::arch::is_aarch64_feature_detected!("aes")),
        ("pmull", std::arch::is_aarch64_feature_detected!("pmull")),
        ("sha2", std::arch::is_aarch64_feature_detected!("sha2")),
        ("sha3", std::arch::is_aarch64_feature_detected!("sha3")),
        ("lse", std::arch::is_aarch64_feature_detected!("lse")),
        ("rcpc", std::arch::is_aarch64_feature_detected!("rcpc")),
    ];
    checks
        .iter()
        .filter_map(|(name, ok)| ok.then(|| (*name).to_string()))
        .collect()
}

pub fn probe_hardware() -> HardwareProfile {
    let mut b = ProbeBuilder::new();

    #[cfg(target_arch = "x86_64")]
    {
        let id = x86::probe_cpuid();
        b.vendor = id.vendor;
        if !id.brand.is_empty() {
            b.cpu_model = id.brand;
        }
        b.cache_line_bytes = id.cache_line_bytes;
        b.microarch_id = id.microarch_id;
        b.cpu_id_raw = id.raw_id;
        b.isa_features.extend(x86::detect_isa_features());
    }

    #[cfg(target_arch = "aarch64")]
    {
        b.isa_features.extend(detect_aarch64_isa_features());
    }

    #[cfg(target_os = "macos")]
    macos::populate(&mut b);

    #[cfg(target_os = "linux")]
    linux::populate(&mut b);

    #[cfg(target_os = "windows")]
    windows::populate(&mut b);

    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use isa::{classify_arm64_midr, classify_x86_microarch};

    #[test]
    fn canonical_isa_normalization() {
        assert_eq!(normalize_isa_feature("FEAT_DotProd"), "dotprod");
        assert_eq!(normalize_isa_feature("asimddp"), "dotprod");
        assert_eq!(normalize_isa_feature("AdvSIMD"), "neon");
        assert_eq!(normalize_isa_feature("sse4.2"), "sse4_2");
        assert_eq!(normalize_isa_feature("avx512_vbmi2"), "avx512vbmi2");
    }

    #[test]
    fn microarch_classifiers() {
        let (v, uarch, human) = classify_arm64_midr(0x41, 0xd4f);
        assert_eq!((v.as_str(), uarch.as_str(), human.as_str()), ("arm", "arm_neoverse_v2", "ARM Neoverse V2"));
        assert_eq!(classify_x86_microarch("amd", 0x1A, 0x44), "amd_zen5");
        assert_eq!(classify_x86_microarch("intel", 0x06, 0xC6), "intel_arrow_lake");
    }

    #[test]
    fn target_match_ranking() {
        let hw = probe_hardware();
        assert_eq!(hw.target_match_rank(&format!("sku:{}", hw.sku_id)), 4);
        assert_eq!(hw.target_match_rank(&format!("microarch:{}", hw.microarch_id)), 3);
        assert_eq!(hw.target_match_rank(&format!("isa:{}", hw.isa_family_id)), 2);
        assert_eq!(hw.target_match_rank("generic"), 1);
        assert_eq!(hw.target_match_rank("sku:totally_different_cpu"), 0);
    }
}
