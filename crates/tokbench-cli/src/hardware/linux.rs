use super::ProbeBuilder;
use super::isa::classify_arm64_midr;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

fn read_mem_gb() -> f64 {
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

fn read_sysfs_caches() -> (BTreeMap<String, u64>, u32) {
    let mut caches = BTreeMap::new();
    let mut line_bytes = 64u32;
    let Ok(entries) = fs::read_dir(Path::new("/sys/devices/system/cpu/cpu0/cache")) else {
        return (caches, line_bytes);
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let level = fs::read_to_string(p.join("level"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        let ctype = fs::read_to_string(p.join("type"))
            .ok()
            .map(|s| s.trim().to_ascii_lowercase());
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

fn read_core_topology(logical_fallback: u32) -> (u32, u32, u32) {
    let Ok(entries) = fs::read_dir(Path::new("/sys/devices/system/cpu")) else {
        return (logical_fallback, logical_fallback, 0);
    };
    let mut phys_cores: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut core_cap: BTreeMap<(u32, u32), u64> = BTreeMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        let Some(rest) = s.strip_prefix("cpu") else {
            continue;
        };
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

fn read_arm64_midr() -> Option<(u32, u32, u64)> {
    if let Ok(hex_str) = fs::read_to_string("/sys/devices/system/cpu/cpu0/regs/identification/midr_el1") {
        let cleaned = hex_str.trim().trim_start_matches("0x").trim_start_matches("0X");
        if let Ok(midr) = u64::from_str_radix(cleaned, 16) {
            let impl_id = ((midr >> 24) & 0xFF) as u32;
            let part = ((midr >> 4) & 0xFFF) as u32;
            return Some((impl_id, part, midr));
        }
    }
    if let Ok(info) = fs::read_to_string("/proc/cpuinfo") {
        let (mut impl_id, mut part) = (None, None);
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
            return Some((i, p, ((i as u64) << 24) | ((p as u64) << 4)));
        }
    }
    None
}

fn read_dmi_cloud_hint() -> Option<String> {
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

fn read_extra_arm64_cpuinfo_features() -> Vec<String> {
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

pub fn populate(b: &mut ProbeBuilder) {
    b.ram_gb = read_mem_gb();
    let (sys_caches, cl) = read_sysfs_caches();
    b.caches_kb = sys_caches;
    if cl >= 32 {
        b.cache_line_bytes = cl;
    }
    let (phys, p, e) = read_core_topology(b.total_cores);
    b.physical_cores = phys;
    b.p_cores = p;
    b.e_cores = e;

    if b.arch == "arm64" {
        b.isa_features.extend(read_extra_arm64_cpuinfo_features());
        if let Some((impl_id, part, midr)) = read_arm64_midr() {
            let (v, uarch, human) = classify_arm64_midr(impl_id, part);
            b.vendor = v;
            b.microarch_id = uarch;
            b.cpu_model = human;
            b.cpu_id_raw = format!("midr_el1:0x{midr:08x}");
            if let Some(dmi) = read_dmi_cloud_hint() {
                if part == 0xd4f {
                    b.cpu_model = format!("AWS Graviton4 ({dmi})");
                } else if part == 0xd40 {
                    b.cpu_model = format!("AWS Graviton3 ({dmi})");
                } else if part == 0xd0c {
                    b.cpu_model = format!("AWS Graviton2 ({dmi})");
                }
            }
        }
    }
}
