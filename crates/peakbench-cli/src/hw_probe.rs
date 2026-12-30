use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub os: String,
    pub arch: String,
    pub cpu_model: String,
    pub sku_id: String,
    pub microarch_id: String,
    pub isa_family_id: String,
    pub inheritance_chain: Vec<String>,
    pub total_cores: u32,
    pub p_cores: u32,
    pub e_cores: u32,
    pub ram_gb: f64,
    pub caches_kb: BTreeMap<String, u64>,
    pub isa_features: Vec<String>,
}

fn run_cmd(prog: &str, args: &[&str]) -> String {
    Command::new(prog)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for ch in s.to_lowercase().chars() {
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

fn infer_microarch(cpu_model: &str, arch: &str) -> String {
    let low = cpu_model.to_lowercase();
    if low.contains("apple m5") { return "apple_m5_series".into(); }
    if low.contains("apple m4") { return "apple_m4_series".into(); }
    if low.contains("apple m3") { return "apple_m3_series".into(); }
    if low.contains("apple m2") { return "apple_m2_series".into(); }
    if low.contains("apple m1") { return "apple_m1_series".into(); }
    if low.contains("ryzen") && (low.contains("9950") || low.contains("9900") || low.contains("9700") || low.contains("9600")) {
        return "amd_zen5".into();
    }
    if low.contains("ryzen") || low.contains("epyc") {
        return "amd_zen_family".into();
    }
    if low.contains("core ultra") { return "intel_core_ultra".into(); }
    if low.contains("intel") { return "intel_x86_family".into(); }
    format!("generic_{arch}")
}

fn infer_isa_family(arch: &str, feats: &[String]) -> String {
    let has = |k: &str| feats.iter().any(|f| f.eq_ignore_ascii_case(k));
    if arch == "aarch64" || arch == "arm64" {
        if has("FEAT_SME2") || has("FEAT_SME") || has("sme") {
            return "arm64_sme".into();
        }
        if has("FEAT_I8MM") || has("i8mm") {
            return "arm64_neon_dotprod_i8mm".into();
        }
        if has("FEAT_DotProd") || has("asimddp") {
            return "arm64_neon_dotprod".into();
        }
        return "arm64_neon".into();
    }
    if has("avx512f") && has("avx512vnni") {
        return "x86_avx512_vnni".into();
    }
    if has("avx512f") {
        return "x86_avx512".into();
    }
    if has("avx2") {
        return "x86_avx2".into();
    }
    format!("generic_{arch}")
}

pub fn probe_hardware() -> HardwareProfile {
    let os = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();
    let mut cpu_model = format!("Unknown {arch}");
    let mut total_cores = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1);
    let mut p_cores = total_cores;
    let mut e_cores = 0u32;
    let mut ram_gb = 0.0f64;
    let mut caches_kb = BTreeMap::new();
    let mut isa_features = Vec::new();

    if os == "macos" {
        let brand = run_cmd("sysctl", &["-n", "machdep.cpu.brand_string"]);
        if !brand.is_empty() {
            cpu_model = brand;
        }
        if let Ok(v) = run_cmd("sysctl", &["-n", "hw.ncpu"]).parse::<u32>() { total_cores = v; }
        if let Ok(v) = run_cmd("sysctl", &["-n", "hw.perflevel0.physicalcpu"]).parse::<u32>() { p_cores = v; }
        if let Ok(v) = run_cmd("sysctl", &["-n", "hw.perflevel1.physicalcpu"]).parse::<u32>() { e_cores = v; }
        if let Ok(mem) = run_cmd("sysctl", &["-n", "hw.memsize"]).parse::<u64>() {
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
            if let Ok(v) = run_cmd("sysctl", &["-n", key]).parse::<u64>() {
                caches_kb.insert(label.into(), v / 1024);
            }
        }
        let interesting = [
            "FEAT_DotProd", "FEAT_I8MM", "FEAT_SME", "FEAT_SME2",
            "FEAT_FP16", "FEAT_BF16", "FEAT_CRC32", "FEAT_AES",
            "FEAT_SHA256", "FEAT_SHA512", "FEAT_SHA3", "FEAT_PMULL", "AdvSIMD", "neon",
        ];
        for line in run_cmd("sysctl", &["hw.optional"]).lines() {
            if let Some(left) = line.strip_suffix(": 1") {
                if let Some(name) = left.split('.').next_back() {
                    if interesting.contains(&name) {
                        isa_features.push(name.to_string());
                    }
                }
            }
        }
    } else if os == "linux" {
        if let Ok(info) = std::fs::read_to_string("/proc/cpuinfo") {
            for line in info.lines() {
                if let Some(rest) = line.strip_prefix("model name") {
                    if let Some((_, val)) = rest.split_once(':') {
                        cpu_model = val.trim().to_string();
                        break;
                    }
                }
            }
            let interesting = [
                "avx2", "avx512f", "avx512bw", "avx512vl", "avx512vnni",
                "bmi2", "fma", "aes", "asimd", "asimddp", "i8mm", "bf16", "sve", "sve2", "sme",
            ];
            for line in info.lines() {
                if line.starts_with("flags") || line.starts_with("Features") {
                    if let Some((_, val)) = line.split_once(':') {
                        for tok in val.split_whitespace() {
                            if interesting.contains(&tok) && !isa_features.iter().any(|x| x == tok) {
                                isa_features.push(tok.to_string());
                            }
                        }
                        break;
                    }
                }
            }
        }
        if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
            for line in meminfo.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    if let Some(kb_str) = rest.split_whitespace().next() {
                        if let Ok(kb) = kb_str.parse::<u64>() {
                            ram_gb = ((kb as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0;
                        }
                    }
                }
            }
        }
    }

    isa_features.sort();
    isa_features.dedup();

    let arch_norm = if arch == "aarch64" { "arm64" } else { &arch };
    let topo = if e_cores > 0 { format!("{}p{}e", p_cores, e_cores) } else { format!("{}c", total_cores) };
    let sku_id = format!("{}_{}_{}", slugify(&cpu_model), topo, arch_norm);
    let microarch_id = infer_microarch(&cpu_model, arch_norm);
    let isa_family_id = infer_isa_family(arch_norm, &isa_features);
    let inheritance_chain = vec![
        "generic".into(),
        format!("isa:{isa_family_id}"),
        format!("microarch:{microarch_id}"),
        format!("sku:{sku_id}"),
    ];

    HardwareProfile {
        os,
        arch: arch_norm.into(),
        cpu_model,
        sku_id,
        microarch_id,
        isa_family_id,
        inheritance_chain,
        total_cores,
        p_cores,
        e_cores,
        ram_gb,
        caches_kb,
        isa_features,
    }
}
