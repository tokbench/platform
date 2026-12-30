use super::ProbeBuilder;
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

fn sysctl_u64(name: &str) -> Option<u64> {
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
        Some(if len == 4 { (val as u32) as u64 } else { val })
    } else {
        None
    }
}

fn sysctl_u32(name: &str) -> Option<u32> {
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

fn sysctl_string(name: &str) -> Option<String> {
    let cname = CString::new(name).ok()?;
    let mut len: usize = 0;
    let rc = unsafe {
        sysctlbyname(cname.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null(), 0)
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
    CStr::from_bytes_until_nul(&buf)
        .ok()
        .and_then(|c| c.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Official XNU `<mach/machine.h>` `CPUFAMILY_ARM_*` constants.
fn apple_cpufamily_to_microarch(family: u32, brand: &str) -> String {
    match family {
        0x1b58_8bb3 => "apple_m1_series".into(), // FIRESTORM_ICESTORM
        0xda33_d83d => "apple_m2_series".into(), // BLIZZARD_AVALANCHE
        0xfa33_415e | 0x5f4d_ea93 | 0x7201_5832 => "apple_m3_series".into(), // IBIZA / LOBOS / PALMA
        0x6f51_29ac | 0x17d5_b93a => "apple_m4_series".into(), // DONAN / BRAVA
        _ => infer_apple_brand_series(brand)
            .unwrap_or_else(|| format!("apple_family_{family:08x}")),
    }
}

fn infer_apple_brand_series(brand: &str) -> Option<String> {
    let low = brand.to_ascii_lowercase();
    for mgen in (1..=9).rev() {
        if low.contains(&format!("apple m{mgen}")) {
            return Some(format!("apple_m{mgen}_series"));
        }
    }
    None
}

pub fn populate(b: &mut ProbeBuilder) {
    if let Some(brand) = sysctl_string("machdep.cpu.brand_string") {
        b.cpu_model = brand;
    }
    if let Some(v) = sysctl_u32("hw.logicalcpu") {
        b.total_cores = v;
    }
    if let Some(v) = sysctl_u32("hw.physicalcpu") {
        b.physical_cores = v;
    }
    if let Some(p) = sysctl_u32("hw.perflevel0.physicalcpu") {
        b.p_cores = p;
        b.e_cores = sysctl_u32("hw.perflevel1.physicalcpu").unwrap_or(0);
    } else {
        b.p_cores = b.physical_cores;
        b.e_cores = 0;
    }
    if let Some(cl) = sysctl_u64("hw.cachelinesize") {
        if cl >= 32 {
            b.cache_line_bytes = cl as u32;
        }
    }
    if let Some(mem) = sysctl_u64("hw.memsize") {
        b.ram_gb = ((mem as f64) / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0;
    }
    for (label, key) in [
        ("p_l1i", "hw.perflevel0.l1icachesize"),
        ("p_l1d", "hw.perflevel0.l1dcachesize"),
        ("p_l2", "hw.perflevel0.l2cachesize"),
        ("e_l1i", "hw.perflevel1.l1icachesize"),
        ("e_l1d", "hw.perflevel1.l1dcachesize"),
        ("e_l2", "hw.perflevel1.l2cachesize"),
    ] {
        if let Some(bytes) = sysctl_u64(key) {
            if bytes > 0 {
                b.caches_kb.insert(label.into(), bytes / 1024);
            }
        }
    }
    if b.caches_kb.is_empty() {
        for (label, key) in [
            ("l1i", "hw.l1icachesize"),
            ("l1d", "hw.l1dcachesize"),
            ("l2", "hw.l2cachesize"),
            ("l3", "hw.l3cachesize"),
        ] {
            if let Some(bytes) = sysctl_u64(key) {
                if bytes > 0 {
                    b.caches_kb.insert(label.into(), bytes / 1024);
                }
            }
        }
    }
    if b.arch == "arm64" {
        b.vendor = "apple".into();
        if let Some(fam) = sysctl_u32("hw.cpufamily") {
            let sub = sysctl_u32("hw.cpusubfamily").unwrap_or(0);
            b.cpu_id_raw = format!("cpufamily:0x{fam:08x}:sub:{sub}");
            b.microarch_id = apple_cpufamily_to_microarch(fam, &b.cpu_model);
        }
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
            if sysctl_u32(sysctl_key) == Some(1) {
                b.isa_features.push(canon.to_string());
            }
        }
    }
}
