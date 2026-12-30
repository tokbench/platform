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

    /// Returns specificity rank for matching a kernel's `target` against this CPU:
    ///   4 = exact sku match
    ///   3 = microarch match
    ///   2 = isa family match
    ///   1 = generic / portable match
    ///   0 = incompatible / different CPU family
    pub fn target_match_rank(&self, target: &str) -> u8 {
        let t = target.trim().to_ascii_lowercase();
        if t == "generic" || t == "generic_safe" || t == "portable" || t == "any" {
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
        // Backwards-compatible matching for legacy unscoped targets like `apple_m3_pro_arm64`
        if t == self.sku_id {
            return 4;
        }
        let model_arch = format!("{}_{}", slugify(&self.cpu_model), self.arch);
        if t == model_arch {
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

pub fn normalize_arch(arch: &str) -> String {
    match arch.trim().to_ascii_lowercase().as_str() {
        "aarch64" | "arm64" => "arm64".into(),
        "x86_64" | "amd64" | "x64" => "x86_64".into(),
        "any" | "generic" | "portable" => "any".into(),
        other => slugify(other),
    }
}

/// Normalize OS-specific feature names (Apple FEAT_*, Linux /proc/cpuinfo flags, Rust target features)
/// into one canonical TokBench ISA vocabulary.
pub fn normalize_isa_feature(raw: &str) -> String {
    let low = raw.trim().to_ascii_lowercase();
    let stripped = low.strip_prefix("feat_").unwrap_or(&low);
    match stripped {
        // ARM64 canonical features
        "asimd" | "advsimd" | "neon" => "neon".into(),
        "asimdhp" | "fphp" | "fp16" => "fp16".into(),
        "asimddp" | "dotprod" => "dotprod".into(),
        "i8mm" => "i8mm".into(),
        "bf16" => "bf16".into(),
        "sve" => "sve".into(),
        "sve2" => "sve2".into(),
        "sme" => "sme".into(),
        "sme2" => "sme2".into(),
        "crc32" => "crc32".into(),
        "aes" => "aes".into(),
        "pmull" => "pmull".into(),
        "sha2" | "sha256" => "sha2".into(),
        "sha3" => "sha3".into(),
        "sha512" => "sha512".into(),
        "atomics" | "lse" => "lse".into(),
        "rcpc" | "lrcpc" => "rcpc".into(),
        // x86_64 canonical features
        "sse4.2" | "sse4_2" | "sse42" => "sse4_2".into(),
        "avx" => "avx".into(),
        "avx2" => "avx2".into(),
        "fma" => "fma".into(),
        "bmi1" => "bmi1".into(),
        "bmi2" => "bmi2".into(),
        "popcnt" => "popcnt".into(),
        "pclmulqdq" => "pclmulqdq".into(),
        "sha" | "sha_ni" => "sha".into(),
        "avxvnni" | "avx_vnni" => "avx_vnni".into(),
        "avx512f" => "avx512f".into(),
        "avx512bw" => "avx512bw".into(),
        "avx512cd" => "avx512cd".into(),
        "avx512dq" => "avx512dq".into(),
        "avx512vl" => "avx512vl".into(),
        "avx512vnni" | "avx512_vnni" => "avx512vnni".into(),
        "avx512vbmi" | "avx512_vbmi" => "avx512vbmi".into(),
        "avx512vbmi2" | "avx512_vbmi2" => "avx512vbmi2".into(),
        "avx512vpopcntdq" | "avx512_vpopcntdq" => "avx512vpopcntdq".into(),
        "avx512bf16" | "avx512_bf16" => "avx512bf16".into(),
        other => slugify(other),
    }
}

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for ch in s.to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_us = false;
        } else if !prev_us && !out.is_empty() {
            out.push('_');
            prev_us = true;
        }
    }
    out.trim_end_matches('_').to_string()
}

pub fn infer_isa_family(arch: &str, feats: &[String]) -> String {
    let has = |k: &str| feats.iter().any(|f| f == k);
    match arch {
        "arm64" => {
            if has("sme2") || has("sme") {
                "arm64_sme".into()
            } else if has("sve2") {
                "arm64_sve2".into()
            } else if has("sve") {
                "arm64_sve".into()
            } else if has("i8mm") && has("dotprod") {
                "arm64_neon_dotprod_i8mm".into()
            } else if has("dotprod") {
                "arm64_neon_dotprod".into()
            } else {
                "arm64_neon".into()
            }
        }
        "x86_64" => {
            if has("avx512f") && has("avx512bw") && has("avx512vl") && has("avx512vbmi2") && has("avx512vnni") {
                "x86_avx512_vnni_vbmi2".into()
            } else if has("avx512f") && has("avx512vnni") {
                "x86_avx512_vnni".into()
            } else if has("avx512f") && has("avx512bw") {
                "x86_avx512".into()
            } else if has("avx2") && has("fma") && has("bmi2") {
                "x86_avx2_bmi2".into()
            } else if has("avx2") {
                "x86_avx2".into()
            } else if has("sse4_2") {
                "x86_sse4_2".into()
            } else {
                "x86_64_baseline".into()
            }
        }
        other => format!("generic_{other}"),
    }
}

/* ============================================================================
 * Platform-native low-level CPU identification
 * ============================================================================ */

#[cfg(target_os = "macos")]
mod macos_sys {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};

    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *const c_void,
            newlen: usize,
        ) -> c_int;
    }

    pub fn sysctl_u64(name: &str) -> Option<u64> {
        let cname = CString::new(name).ok()?;
        let mut val: u64 = 0;
        let mut len = std::mem::size_of::<u64>();
        let rc = unsafe {
            sysctlbyname(
                cname.as_ptr(),
                (&mut val as *mut u64).cast::<c_void>(),
                &mut len,
                std::ptr::null(),
                0,
            )
        };
        if rc == 0 {
            if len == 4 {
                // Handle 32-bit sysctl integer safely on little-endian
                Some((val as u32) as u64)
            } else {
                Some(val)
            }
        } else {
            None
        }
    }

    pub fn sysctl_u32(name: &str) -> Option<u32> {
        let cname = CString::new(name).ok()?;
        let mut val: u32 = 0;
        let mut len = std::mem::size_of::<u32>();
        let rc = unsafe {
            sysctlbyname(
                cname.as_ptr(),
                (&mut val as *mut u32).cast::<c_void>(),
                &mut len,
                std::ptr::null(),
                0,
            )
        };
        if rc == 0 { Some(val) } else { None }
    }

    pub fn sysctl_string(name: &str) -> Option<String> {
        let cname = CString::new(name).ok()?;
        let mut len: usize = 0;
        let rc = unsafe {
            sysctlbyname(
                cname.as_ptr(),
                std::ptr::null_mut(),
                &mut len,
                std::ptr::null(),
                0,
            )
        };
        if rc != 0 || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        let rc2 = unsafe {
            sysctlbyname(
                cname.as_ptr(),
                buf.as_mut_ptr().cast::<c_void>(),
                &mut len,
                std::ptr::null(),
                0,
            )
        };
        if rc2 != 0 {
            return None;
        }
        let s = CStr::from_bytes_until_nul(&buf)
            .ok()
            .and_then(|c| c.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        s
    }

    /// Official XNU `<mach/machine.h>` `CPUFAMILY_ARM_*` constants.
    pub fn apple_cpufamily_to_microarch(family: u32, brand: &str) -> String {
        match family {
            0x1b58_8bb3 => "apple_m1_series".into(), // FIRESTORM_ICESTORM (M1/Pro/Max/Ultra)
            0xda33_d83d => "apple_m2_series".into(), // BLIZZARD_AVALANCHE (M2/Pro/Max/Ultra)
            0xfa33_415e | 0x5f4d_ea93 | 0x7201_5832 => "apple_m3_series".into(), // IBIZA / LOBOS / PALMA
            0x6f51_29ac | 0x17d5_b93a => "apple_m4_series".into(), // DONAN / BRAVA
            0xf76c_5b1a | 0xab34_5f09 | 0x01d7_a72b | 0x6d0c_cb0c | 0x7db5_6df1 | 0x3765_2b0c => {
                // Newer Apple Silicon families; refine with brand string when available
                infer_apple_brand_series(brand).unwrap_or_else(|| format!("apple_family_{family:08x}"))
            }
            _ => infer_apple_brand_series(brand).unwrap_or_else(|| format!("apple_family_{family:08x}")),
        }
    }

    fn infer_apple_brand_series(brand: &str) -> Option<String> {
        let low = brand.to_ascii_lowercase();
        for mgen in (1..=9).rev() {
            let needle = format!("apple m{mgen}");
            if low.contains(&needle) {
                return Some(format!("apple_m{mgen}_series"));
            }
        }
        None
    }
}

#[cfg(target_arch = "x86_64")]
mod x86_probe {
    use core::arch::x86_64::{__cpuid, __cpuid_count};

    pub struct X86Identity {
        pub vendor: String,
        pub brand: String,
        pub family: u32,
        pub model: u32,
        pub stepping: u32,
        pub cache_line_bytes: u32,
        pub microarch_id: String,
        pub raw_id: String,
    }

    pub fn probe_cpuid() -> X86Identity {
        let leaf0 = unsafe { __cpuid(0) };
        let mut vbytes = [0u8; 12];
        vbytes[0..4].copy_from_slice(&leaf0.ebx.to_le_bytes());
        vbytes[4..8].copy_from_slice(&leaf0.edx.to_le_bytes());
        vbytes[8..12].copy_from_slice(&leaf0.ecx.to_le_bytes());
        let vendor_str = String::from_utf8_lossy(&vbytes).trim().to_string();

        let leaf1 = unsafe { __cpuid(1) };
        let stepping = leaf1.eax & 0xF;
        let base_model = (leaf1.eax >> 4) & 0xF;
        let base_family = (leaf1.eax >> 8) & 0xF;
        let ext_model = (leaf1.eax >> 16) & 0xF;
        let ext_family = (leaf1.eax >> 20) & 0xFF;

        let family = if base_family == 0xF {
            base_family + ext_family
        } else {
            base_family
        };
        let model = if base_family == 0x6 || base_family == 0xF {
            (ext_model << 4) | base_model
        } else {
            base_model
        };
        let clflush = ((leaf1.ebx >> 8) & 0xFF) * 8;
        let cache_line_bytes = if clflush >= 32 { clflush } else { 64 };

        let max_ext = unsafe { __cpuid(0x8000_0000) }.eax;
        let mut brand = String::new();
        if max_ext >= 0x8000_0004 {
            let mut bbytes = [0u8; 48];
            for (i, leaf_id) in [0x8000_0002u32, 0x8000_0003, 0x8000_0004].iter().enumerate() {
                let r = unsafe { __cpuid(*leaf_id) };
                let off = i * 16;
                bbytes[off..off + 4].copy_from_slice(&r.eax.to_le_bytes());
                bbytes[off + 4..off + 8].copy_from_slice(&r.ebx.to_le_bytes());
                bbytes[off + 8..off + 12].copy_from_slice(&r.ecx.to_le_bytes());
                bbytes[off + 12..off + 16].copy_from_slice(&r.edx.to_le_bytes());
            }
            let raw_brand = String::from_utf8_lossy(&bbytes);
            brand = raw_brand
                .trim_matches('\0')
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
        }
        // Touch leaf 7 subleaf 0 to keep __cpuid_count used / sanity-check extended features
        let _ = unsafe { __cpuid_count(7, 0) };

        let vendor = match vendor_str.as_str() {
            "GenuineIntel" => "intel".to_string(),
            "AuthenticAMD" => "amd".to_string(),
            other => super::slugify(other),
        };
        let microarch_id = classify_x86_microarch(&vendor, family, model);
        let raw_id = format!("cpuid:{vendor}:f{family:x}_m{model:x}_s{stepping:x}");
        X86Identity {
            vendor,
            brand,
            family,
            model,
            stepping,
            cache_line_bytes,
            microarch_id,
            raw_id,
        }
    }

    pub fn classify_x86_microarch(vendor: &str, family: u32, model: u32) -> String {
        match vendor {
            "amd" => match family {
                0x1A => "amd_zen5".into(),
                0x19 => match model {
                    0x10..=0x1F | 0x60..=0x7F | 0xA0..=0xAF => "amd_zen4".into(),
                    _ => "amd_zen3".into(),
                },
                0x17 => match model {
                    0x30..=0x7F | 0x90..=0x9F => "amd_zen2".into(),
                    _ => "amd_zen1".into(),
                },
                _ => format!("amd_f{family:x}_m{model:x}"),
            },
            "intel" if family == 0x06 => match model {
                0xC5 | 0xC6 => "intel_arrow_lake".into(),
                0xBD => "intel_lunar_lake".into(),
                0xAA | 0xAC => "intel_meteor_lake".into(),
                0xB7 | 0xBA | 0xBF => "intel_raptor_lake".into(),
                0x97 | 0x9A => "intel_alder_lake".into(),
                0xAD | 0xAE => "intel_granite_rapids".into(),
                0xCF => "intel_emerald_rapids".into(),
                0x8F => "intel_sapphire_rapids".into(),
                0x6A | 0x6C | 0x7E => "intel_ice_lake".into(),
                0x8C | 0x8D => "intel_tiger_lake".into(),
                0xA7 => "intel_rocket_lake".into(),
                0x4E | 0x55 | 0x5E | 0x8E | 0x9E | 0xA5 | 0xA6 => "intel_skylake_family".into(),
                _ => format!("intel_f{family:x}_m{model:x}"),
            },
            _ => format!("{vendor}_f{family:x}_m{model:x}"),
        }
    }

    pub fn detect_isa_features() -> Vec<String> {
        let mut out = Vec::new();
        let checks: &[(&str, bool)] = &[
            ("sse4_2", std::arch::is_x86_feature_detected!("sse4.2")),
            ("popcnt", std::arch::is_x86_feature_detected!("popcnt")),
            ("aes", std::arch::is_x86_feature_detected!("aes")),
            ("pclmulqdq", std::arch::is_x86_feature_detected!("pclmulqdq")),
            ("sha", std::arch::is_x86_feature_detected!("sha")),
            ("avx", std::arch::is_x86_feature_detected!("avx")),
            ("avx2", std::arch::is_x86_feature_detected!("avx2")),
            ("fma", std::arch::is_x86_feature_detected!("fma")),
            ("bmi1", std::arch::is_x86_feature_detected!("bmi1")),
            ("bmi2", std::arch::is_x86_feature_detected!("bmi2")),
            ("avx_vnni", std::arch::is_x86_feature_detected!("avxvnni")),
            ("avx512f", std::arch::is_x86_feature_detected!("avx512f")),
            ("avx512bw", std::arch::is_x86_feature_detected!("avx512bw")),
            ("avx512cd", std::arch::is_x86_feature_detected!("avx512cd")),
            ("avx512dq", std::arch::is_x86_feature_detected!("avx512dq")),
            ("avx512vl", std::arch::is_x86_feature_detected!("avx512vl")),
            ("avx512vnni", std::arch::is_x86_feature_detected!("avx512vnni")),
            ("avx512vbmi", std::arch::is_x86_feature_detected!("avx512vbmi")),
            ("avx512vbmi2", std::arch::is_x86_feature_detected!("avx512vbmi2")),
            ("avx512vpopcntdq", std::arch::is_x86_feature_detected!("avx512vpopcntdq")),
            ("avx512bf16", std::arch::is_x86_feature_detected!("avx512bf16")),
        ];
        for (name, present) in checks {
            if *present {
                out.push((*name).to_string());
            }
        }
        out
    }
}

#[cfg(target_arch = "aarch64")]
fn detect_aarch64_isa_features() -> Vec<String> {
    let mut out = Vec::new();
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
    for (name, present) in checks {
        if *present {
            out.push((*name).to_string());
        }
    }
    out
}

/// Classify ARM64 MIDR_EL1 `(implementer, part)` into `(vendor, microarch_id, human_model)`.
#[allow(dead_code)]
pub fn classify_arm64_midr(implementer: u32, part: u32) -> (String, String, String) {
    match (implementer, part) {
        (0x41, 0xd0c) => ("arm".into(), "arm_neoverse_n1".into(), "ARM Neoverse N1".into()),
        (0x41, 0xd40) => ("arm".into(), "arm_neoverse_v1".into(), "ARM Neoverse V1".into()),
        (0x41, 0xd49) => ("arm".into(), "arm_neoverse_n2".into(), "ARM Neoverse N2".into()),
        (0x41, 0xd4f) => ("arm".into(), "arm_neoverse_v2".into(), "ARM Neoverse V2".into()),
        (0x41, 0xd8e) => ("arm".into(), "arm_neoverse_n3".into(), "ARM Neoverse N3".into()),
        (0x41, 0xd84) => ("arm".into(), "arm_neoverse_v3".into(), "ARM Neoverse V3".into()),
        (0x41, 0xd0b) => ("arm".into(), "arm_cortex_a76".into(), "ARM Cortex-A76".into()),
        (0x41, 0xd41) => ("arm".into(), "arm_cortex_a78".into(), "ARM Cortex-A78".into()),
        (0x41, 0xd44) => ("arm".into(), "arm_cortex_x1".into(), "ARM Cortex-X1".into()),
        (0x41, 0xd48) => ("arm".into(), "arm_cortex_x2".into(), "ARM Cortex-X2".into()),
        (0x41, 0xd4e) => ("arm".into(), "arm_cortex_x3".into(), "ARM Cortex-X3".into()),
        (0x41, 0xd82) => ("arm".into(), "arm_cortex_x4".into(), "ARM Cortex-X4".into()),
        (0x41, 0xd85) => ("arm".into(), "arm_cortex_x925".into(), "ARM Cortex-X925".into()),
        (0xc0, 0xac3 | 0xac4) => ("ampere".into(), "ampere_one".into(), "AmpereOne".into()),
        (0x51, 0x001) => ("qualcomm".into(), "qualcomm_oryon".into(), "Qualcomm Oryon".into()),
        (0x61, _) => ("apple".into(), format!("apple_part_{part:03x}"), format!("Apple Silicon (0x{part:03x})")),
        _ => (
            format!("arm_impl_{implementer:02x}"),
            format!("arm_{implementer:02x}_{part:03x}"),
            format!("ARM64 (impl=0x{implementer:02x}, part=0x{part:03x})"),
        ),
    }
}

#[cfg(target_os = "linux")]
mod linux_sys {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::Path;

    pub fn read_mem_gb() -> f64 {
        let Ok(meminfo) = fs::read_to_string("/proc/meminfo") else {
            return 0.0;
        };
        for line in meminfo.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse::<u64>().ok()) {
                    return ((kb as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0;
                }
            }
        }
        0.0
    }

    pub fn read_sysfs_caches() -> (BTreeMap<String, u64>, u32) {
        let mut caches = BTreeMap::new();
        let mut line_bytes = 64u32;
        let cache_dir = Path::new("/sys/devices/system/cpu/cpu0/cache");
        let Ok(entries) = fs::read_dir(cache_dir) else {
            return (caches, line_bytes);
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let level = fs::read_to_string(p.join("level"))
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok());
            let ctype = fs::read_to_string(p.join("type")).ok().map(|s| s.trim().to_ascii_lowercase());
            let size_raw = fs::read_to_string(p.join("size")).ok();
            if let Some(ls) = fs::read_to_string(p.join("coherency_line_size"))
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
            {
                if ls >= 32 {
                    line_bytes = ls;
                }
            }
            if let (Some(lvl), Some(ct), Some(sz)) = (level, ctype, size_raw) {
                if let Some(kb) = parse_size_kb(&sz) {
                    let key = match (lvl, ct.as_str()) {
                        (1, "instruction") => "l1i".to_string(),
                        (1, "data") => "l1d".to_string(),
                        (2, _) => "l2".to_string(),
                        (3, _) => "l3".to_string(),
                        _ => format!("l{lvl}_{ct}"),
                    };
                    caches.insert(key, kb);
                }
            }
        }
        (caches, line_bytes)
    }

    fn parse_size_kb(s: &str) -> Option<u64> {
        let s = s.trim();
        if let Some(n) = s.strip_suffix('K').or_else(|| s.strip_suffix('k')) {
            n.parse::<u64>().ok()
        } else if let Some(n) = s.strip_suffix('M').or_else(|| s.strip_suffix('m')) {
            n.parse::<u64>().ok().map(|v| v * 1024)
        } else {
            s.parse::<u64>().ok().map(|b| b / 1024)
        }
    }

    /// Reads physical core count and P/E hybrid core split from Linux sysfs topology/capacity.
    pub fn read_core_topology(logical_fallback: u32) -> (u32, u32, u32) {
        let cpu_root = Path::new("/sys/devices/system/cpu");
        let Ok(entries) = fs::read_dir(cpu_root) else {
            return (logical_fallback, logical_fallback, 0);
        };
        let mut phys_cores: BTreeSet<(u32, u32)> = BTreeSet::new();
        let mut core_cap: BTreeMap<(u32, u32), u64> = BTreeMap::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            let Some(rest) = s.strip_prefix("cpu") else { continue };
            if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let p = entry.path();
            let pkg = fs::read_to_string(p.join("topology/physical_package_id"))
                .ok()
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or(0);
            let core = fs::read_to_string(p.join("topology/core_id"))
                .ok()
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or_else(|| rest.parse::<u32>().unwrap_or(0));
            let key = (pkg, core);
            phys_cores.insert(key);

            let cap = fs::read_to_string(p.join("cpu_capacity"))
                .ok()
                .and_then(|v| v.trim().parse::<u64>().ok())
                .or_else(|| {
                    fs::read_to_string(p.join("cpufreq/cpuinfo_max_freq"))
                        .ok()
                        .and_then(|v| v.trim().parse::<u64>().ok())
                });
            if let Some(c) = cap {
                core_cap.entry(key).and_modify(|e| *e = (*e).max(c)).or_insert(c);
            }
        }
        let physical = if phys_cores.is_empty() {
            logical_fallback
        } else {
            phys_cores.len() as u32
        };
        if core_cap.len() == physical as usize {
            let max_c = core_cap.values().copied().max().unwrap_or(0);
            let min_c = core_cap.values().copied().min().unwrap_or(0);
            if max_c > 0 && min_c * 100 < max_c * 90 {
                let p_cnt = core_cap.values().filter(|&&c| c * 100 >= max_c * 90).count() as u32;
                let e_cnt = physical.saturating_sub(p_cnt);
                return (physical, p_cnt, e_cnt);
            }
        }
        (physical, physical, 0)
    }

    pub fn read_arm64_midr() -> Option<(u32, u32, u64)> {
        if let Ok(hex_str) = fs::read_to_string("/sys/devices/system/cpu/cpu0/regs/identification/midr_el1") {
            let cleaned = hex_str.trim().trim_start_matches("0x").trim_start_matches("0X");
            if let Ok(midr) = u64::from_str_radix(cleaned, 16) {
                let impl_id = ((midr >> 24) & 0xFF) as u32;
                let part = ((midr >> 4) & 0xFFF) as u32;
                return Some((impl_id, part, midr));
            }
        }
        if let Ok(info) = fs::read_to_string("/proc/cpuinfo") {
            let mut impl_id = None;
            let mut part = None;
            for line in info.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let k = k.trim();
                    let v = v.trim().trim_start_matches("0x").trim_start_matches("0X");
                    if k == "CPU implementer" && impl_id.is_none() {
                        impl_id = u32::from_str_radix(v, 16).ok();
                    } else if k == "CPU part" && part.is_none() {
                        part = u32::from_str_radix(v, 16).ok();
                    }
                }
            }
            if let (Some(i), Some(p)) = (impl_id, part) {
                let synth = ((i as u64) << 24) | ((p as u64) << 4);
                return Some((i, p, synth));
            }
        }
        None
    }

    pub fn read_dmi_cloud_hint() -> Option<String> {
        let product = fs::read_to_string("/sys/devices/virtual/dmi/id/product_name")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let vendor = fs::read_to_string("/sys/devices/virtual/dmi/id/sys_vendor")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if vendor.to_ascii_lowercase().contains("amazon") {
            return product;
        }
        None
    }

    pub fn read_extra_arm64_cpuinfo_features() -> Vec<String> {
        let mut out = Vec::new();
        let Ok(info) = fs::read_to_string("/proc/cpuinfo") else {
            return out;
        };
        for line in info.lines() {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim() == "Features" {
                    for tok in v.split_whitespace() {
                        if matches!(tok, "sme" | "sme2") {
                            out.push(tok.to_string());
                        }
                    }
                    break;
                }
            }
        }
        out
    }
}

#[cfg(target_os = "windows")]
mod windows_sys {
    use std::ffi::{CStr, CString, c_char, c_void};

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueA(
            hkey: isize,
            lp_sub_key: *const c_char,
            lp_value: *const c_char,
            dw_flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;

    pub fn read_mem_gb() -> f64 {
        let mut st = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        let ok = unsafe { GlobalMemoryStatusEx(&mut st) };
        if ok != 0 && st.ull_total_phys > 0 {
            ((st.ull_total_phys as f64) / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0
        } else {
            0.0
        }
    }

    pub fn read_cpu_reg_string(value_name: &str) -> Option<String> {
        let sub = CString::new("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0").ok()?;
        let val = CString::new(value_name).ok()?;
        let mut buf = vec![0u8; 256];
        let mut len = buf.len() as u32;
        let rc = unsafe {
            RegGetValueA(
                HKEY_LOCAL_MACHINE,
                sub.as_ptr(),
                val.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast::<c_void>(),
                &mut len,
            )
        };
        if rc != 0 || len == 0 {
            return None;
        }
        CStr::from_bytes_until_nul(&buf)
            .ok()
            .and_then(|c| c.to_str().ok())
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty())
    }

    pub fn classify_win_arm64(brand: &str, ident: &str) -> (String, String) {
        let hay = format!("{} {}", brand.to_ascii_lowercase(), ident.to_ascii_lowercase());
        if hay.contains("snapdragon") || hay.contains("oryon") || hay.contains("qualcomm") {
            ("qualcomm".into(), "qualcomm_oryon".into())
        } else if hay.contains("cobalt 100") || hay.contains("neoverse-n2") || hay.contains("neoverse n2") {
            ("arm".into(), "arm_neoverse_n2".into())
        } else if hay.contains("neoverse-v2") || hay.contains("neoverse v2") {
            ("arm".into(), "arm_neoverse_v2".into())
        } else if hay.contains("neoverse-n1") || hay.contains("neoverse n1") {
            ("arm".into(), "arm_neoverse_n1".into())
        } else if hay.contains("ampere") {
            ("ampere".into(), "ampere_one".into())
        } else if hay.contains("apple") {
            ("apple".into(), "apple_silicon_vm".into())
        } else {
            ("arm".into(), "generic_arm64".into())
        }
    }
}

pub fn probe_hardware() -> HardwareProfile {
    let os = std::env::consts::OS.to_string();
    let arch = normalize_arch(std::env::consts::ARCH);
    let mut total_cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1);
    let mut physical_cores = total_cores;
    #[allow(unused_assignments)]
    let mut p_cores = total_cores;
    #[allow(unused_assignments)]
    let mut e_cores = 0u32;
    let mut cache_line_bytes = 64u32;
    let mut ram_gb = 0.0f64;
    let mut caches_kb = BTreeMap::new();
    let mut isa_features: Vec<String> = Vec::new();
    let mut vendor = "unknown".to_string();
    let mut cpu_model = format!("Unknown {arch}");
    let mut cpu_id_raw = String::new();
    let mut microarch_id = format!("generic_{arch}");

    // 1. Hardware-instruction level ISA & CPUID probing (cross-OS!)
    #[cfg(target_arch = "x86_64")]
    {
        let id = x86_probe::probe_cpuid();
        vendor = id.vendor;
        if !id.brand.is_empty() {
            cpu_model = id.brand;
        }
        cache_line_bytes = id.cache_line_bytes;
        microarch_id = id.microarch_id;
        cpu_id_raw = id.raw_id;
        isa_features.extend(x86_probe::detect_isa_features());
    }

    #[cfg(target_arch = "aarch64")]
    {
        isa_features.extend(detect_aarch64_isa_features());
    }

    // 2. OS-native topology, caches, memory, and ARM64 CPU identity (zero subprocesses!)
    #[cfg(target_os = "macos")]
    {
        if let Some(brand) = macos_sys::sysctl_string("machdep.cpu.brand_string") {
            cpu_model = brand;
        }
        if let Some(v) = macos_sys::sysctl_u32("hw.logicalcpu") {
            total_cores = v;
        }
        if let Some(v) = macos_sys::sysctl_u32("hw.physicalcpu") {
            physical_cores = v;
        }
        if let Some(p) = macos_sys::sysctl_u32("hw.perflevel0.physicalcpu") {
            p_cores = p;
            e_cores = macos_sys::sysctl_u32("hw.perflevel1.physicalcpu").unwrap_or(0);
        } else {
            p_cores = physical_cores;
            e_cores = 0;
        }
        if let Some(cl) = macos_sys::sysctl_u64("hw.cachelinesize") {
            if cl >= 32 {
                cache_line_bytes = cl as u32;
            }
        }
        if let Some(mem) = macos_sys::sysctl_u64("hw.memsize") {
            ram_gb = ((mem as f64) / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0;
        }
        for (label, key) in [
            ("p_l1i", "hw.perflevel0.l1icachesize"),
            ("p_l1d", "hw.perflevel0.l1dcachesize"),
            ("p_l2", "hw.perflevel0.l2cachesize"),
            ("e_l1i", "hw.perflevel1.l1icachesize"),
            ("e_l1d", "hw.perflevel1.l1dcachesize"),
            ("e_l2", "hw.perflevel1.l2cachesize"),
        ] {
            if let Some(bytes) = macos_sys::sysctl_u64(key) {
                if bytes > 0 {
                    caches_kb.insert(label.into(), bytes / 1024);
                }
            }
        }
        if caches_kb.is_empty() {
            for (label, key) in [
                ("l1i", "hw.l1icachesize"),
                ("l1d", "hw.l1dcachesize"),
                ("l2", "hw.l2cachesize"),
                ("l3", "hw.l3cachesize"),
            ] {
                if let Some(bytes) = macos_sys::sysctl_u64(key) {
                    if bytes > 0 {
                        caches_kb.insert(label.into(), bytes / 1024);
                    }
                }
            }
        }
        if arch == "arm64" {
            vendor = "apple".into();
            if let Some(fam) = macos_sys::sysctl_u32("hw.cpufamily") {
                let sub = macos_sys::sysctl_u32("hw.cpusubfamily").unwrap_or(0);
                cpu_id_raw = format!("cpufamily:0x{fam:08x}:sub:{sub}");
                microarch_id = macos_sys::apple_cpufamily_to_microarch(fam, &cpu_model);
            }
            // Supplement Rust std detection with Apple-specific sysctl optional flags (e.g. SME/SME2/SHA512)
            for (sysctl_key, canon) in [
                ("hw.optional.neon", "neon"),
                ("hw.optional.arm.FEAT_FP16", "fp16"),
                ("hw.optional.arm.FEAT_DotProd", "dotprod"),
                ("hw.optional.arm.FEAT_I8MM", "i8mm"),
                ("hw.optional.arm.FEAT_BF16", "bf16"),
                ("hw.optional.arm.FEAT_SME", "sme"),
                ("hw.optional.arm.FEAT_SME2", "sme2"),
                ("hw.optional.arm.FEAT_CRC32", "crc32"),
                ("hw.optional.arm.FEAT_AES", "aes"),
                ("hw.optional.arm.FEAT_PMULL", "pmull"),
                ("hw.optional.arm.FEAT_SHA256", "sha2"),
                ("hw.optional.arm.FEAT_SHA3", "sha3"),
                ("hw.optional.arm.FEAT_SHA512", "sha512"),
                ("hw.optional.arm.FEAT_LSE", "lse"),
                ("hw.optional.arm.FEAT_LRCPC", "rcpc"),
            ] {
                if macos_sys::sysctl_u32(sysctl_key) == Some(1) {
                    isa_features.push(canon.to_string());
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        ram_gb = linux_sys::read_mem_gb();
        let (sys_caches, cl) = linux_sys::read_sysfs_caches();
        caches_kb = sys_caches;
        if cl >= 32 {
            cache_line_bytes = cl;
        }
        let (phys, p, e) = linux_sys::read_core_topology(total_cores);
        physical_cores = phys;
        p_cores = p;
        e_cores = e;

        if arch == "arm64" {
            isa_features.extend(linux_sys::read_extra_arm64_cpuinfo_features());
            if let Some((impl_id, part, midr)) = linux_sys::read_arm64_midr() {
                let (v, uarch, human) = classify_arm64_midr(impl_id, part);
                vendor = v;
                microarch_id = uarch;
                cpu_model = human;
                cpu_id_raw = format!("midr_el1:0x{midr:08x}");
                if let Some(dmi) = linux_sys::read_dmi_cloud_hint() {
                    if part == 0xd4f {
                        cpu_model = format!("AWS Graviton4 ({dmi})");
                    } else if part == 0xd40 {
                        cpu_model = format!("AWS Graviton3 ({dmi})");
                    } else if part == 0xd0c {
                        cpu_model = format!("AWS Graviton2 ({dmi})");
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        ram_gb = windows_sys::read_mem_gb();
        if let Some(brand) = windows_sys::read_cpu_reg_string("ProcessorNameString") {
            if cpu_model.starts_with("Unknown ") || cpu_model.is_empty() {
                cpu_model = brand;
            }
        }
        if arch == "arm64" {
            let ident = windows_sys::read_cpu_reg_string("Identifier").unwrap_or_default();
            let (v, uarch) = windows_sys::classify_win_arm64(&cpu_model, &ident);
            vendor = v;
            microarch_id = uarch;
            if cpu_id_raw.is_empty() {
                cpu_id_raw = if !ident.is_empty() {
                    format!("win_arm64:{ident}")
                } else {
                    "win_arm64".into()
                };
            }
        }
    }

    // Normalize & deduplicate canonical ISA features
    isa_features = isa_features
        .into_iter()
        .map(|f| normalize_isa_feature(&f))
        .filter(|f| !f.is_empty())
        .collect();
    isa_features.sort();
    isa_features.dedup();

    let topo = if e_cores > 0 {
        format!("{p_cores}p{e_cores}e")
    } else {
        format!("{physical_cores}c")
    };
    let model_slug = {
        let s = slugify(&cpu_model);
        if s.is_empty() || s.starts_with("unknown_") {
            microarch_id.clone()
        } else {
            s
        }
    };
    let sku_id = format!("{model_slug}_{topo}_{arch}");
    let isa_family_id = infer_isa_family(&arch, &isa_features);
    let inheritance_chain = vec![
        "generic".into(),
        format!("isa:{isa_family_id}"),
        format!("microarch:{microarch_id}"),
        format!("sku:{sku_id}"),
    ];

    HardwareProfile {
        os,
        arch,
        vendor,
        cpu_model,
        cpu_id_raw,
        sku_id,
        microarch_id,
        isa_family_id,
        inheritance_chain,
        total_cores,
        physical_cores,
        p_cores,
        e_cores,
        cache_line_bytes,
        ram_gb,
        caches_kb,
        isa_features,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_isa_normalization() {
        assert_eq!(normalize_isa_feature("FEAT_DotProd"), "dotprod");
        assert_eq!(normalize_isa_feature("asimddp"), "dotprod");
        assert_eq!(normalize_isa_feature("AdvSIMD"), "neon");
        assert_eq!(normalize_isa_feature("sse4.2"), "sse4_2");
        assert_eq!(normalize_isa_feature("avx512_vbmi2"), "avx512vbmi2");
    }

    #[test]
    fn arm64_midr_classification() {
        let (v, uarch, human) = classify_arm64_midr(0x41, 0xd4f);
        assert_eq!(v, "arm");
        assert_eq!(uarch, "arm_neoverse_v2");
        assert_eq!(human, "ARM Neoverse V2");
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
