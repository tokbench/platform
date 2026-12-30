use libloading::{Library, Symbol};
use serde::{Deserialize, Serialize};
use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
}

pub fn pin_pcore() {
    #[cfg(target_os = "macos")]
    unsafe {
        const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
        pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

/* Deterministic SplitMix64 matching core/verifier_common.h bit-for-bit */
struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self { Self(if seed != 0 { seed } else { 0x9E3779B97F4A7C15 }) }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn u32(&mut self) -> u32 { (self.next() >> 32) as u32 }
    fn f64(&mut self) -> f64 { ((self.next() >> 11) as f64) * (1.0 / 9007199254740992.0) }
}

fn fp32_to_fp16(f: f32) -> u16 {
    let u = f.to_bits();
    let sign = ((u >> 16) & 0x8000) as u16;
    let exp = (((u >> 23) & 0xFF) as i32) - 127 + 15;
    let mant = ((u >> 13) & 0x03FF) as u16;
    if exp <= 0 { return sign; }
    if exp >= 31 { return sign | 0x7C00; }
    sign | ((exp as u16) << 10) | mant
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BurstResult {
    pub problem: String,
    pub tier: String,
    pub kernel_name: String,
    pub score: f64,
    pub unit: String,
    pub cold_ns: f64,
    pub peak_ns: f64,
    pub p50_ns: f64,
    pub cv_pct: f64,
    pub ramp_ratio: f64,
}

fn summarize(problem: &str, tier: &str, kernel_name: &str, unit: &str, work_units: f64, cold_ns: u64, mut samples: Vec<u64>) -> BurstResult {
    samples.sort_unstable();
    let n = samples.len();
    let peak_ns = samples[0] as f64;
    let p50_ns = samples[n / 2] as f64;
    let mean = samples.iter().map(|&x| x as f64).sum::<f64>() / (n as f64);
    let var = samples.iter().map(|&x| { let d = x as f64 - mean; d * d }).sum::<f64>() / (n as f64);
    let cv_pct = if mean > 0.0 { (var.sqrt() / mean) * 100.0 } else { 0.0 };
    let score = work_units / (peak_ns * 1e-9);
    BurstResult {
        problem: problem.into(),
        tier: tier.into(),
        kernel_name: kernel_name.into(),
        score: (score * 1000.0).round() / 1000.0,
        unit: unit.into(),
        cold_ns: cold_ns as f64,
        peak_ns,
        p50_ns,
        cv_pct: (cv_pct * 100.0).round() / 100.0,
        ramp_ratio: ((cold_ns as f64 / peak_ns.max(1.0)) * 100.0).round() / 100.0,
    }
}

fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v & 0x7F) as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn encode_utf8_cp(cp: u32, out: &mut Vec<u8>) {
    if cp <= 0x7F { out.push(cp as u8); }
    else if cp <= 0x7FF {
        out.push((0xC0 | (cp >> 6)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    } else if cp <= 0xFFFF {
        out.push((0xE0 | (cp >> 12)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    } else {
        out.push((0xF0 | (cp >> 18)) as u8);
        out.push((0x80 | ((cp >> 12) & 0x3F)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    }
}

fn lz4_compress_ref(src: &[u8]) -> Vec<u8> {
    let mut htab = [-1i32; 4096];
    let mut out = Vec::with_capacity(src.len());
    let mut ip = 0usize;
    let mut anchor = 0usize;
    let mflimit = src.len().saturating_sub(12);
    let emit_len = |out: &mut Vec<u8>, mut len: usize| {
        while len >= 255 { out.push(255); len -= 255; }
        out.push(len as u8);
    };
    while ip < mflimit {
        let v = u32::from_le_bytes([src[ip], src[ip+1], src[ip+2], src[ip+3]]);
        let h = ((v.wrapping_mul(2654435761)) >> 20) as usize & 4095;
        let ref_i = htab[h];
        htab[h] = ip as i32;
        if ref_i >= 0 {
            let ri = ref_i as usize;
            let dist = ip - ri;
            if dist >= 1 && dist <= 65535 {
                let rv = u32::from_le_bytes([src[ri], src[ri+1], src[ri+2], src[ri+3]]);
                if rv == v {
                    let mut ml = 4usize;
                    while ip + ml < src.len() - 5 && src[ri + ml] == src[ip + ml] { ml += 1; }
                    let lit_len = ip - anchor;
                    let ml_code = ml - 4;
                    let tok = (((lit_len.min(15)) << 4) | ml_code.min(15)) as u8;
                    out.push(tok);
                    if lit_len >= 15 { emit_len(&mut out, lit_len - 15); }
                    out.extend_from_slice(&src[anchor..ip]);
                    out.extend_from_slice(&(dist as u16).to_le_bytes());
                    if ml_code >= 15 { emit_len(&mut out, ml_code - 15); }
                    ip += ml;
                    anchor = ip;
                    continue;
                }
            }
        }
        ip += 1;
    }
    let last_lit = src.len() - anchor;
    out.push(((last_lit.min(15)) << 4) as u8);
    if last_lit >= 15 { emit_len(&mut out, last_lit - 15); }
    out.extend_from_slice(&src[anchor..]);
    out
}

/// Zero-compiler end-user execution of a signed shared library (.dylib / .so) via dlopen!
pub fn run_signed_dylib(problem: &str, tier: &str, kernel_name: &str, lib_path: &Path) -> Result<BurstResult, String> {
    pin_pcore();
    let lib = unsafe { Library::new(lib_path) }.map_err(|e| format!("dlopen failed: {e}"))?;

    match problem {
        "varint_decode" => {
            let func: Symbol<unsafe extern "C" fn(*const u8, usize, *mut u64, usize) -> usize> =
                unsafe { lib.get(b"pb_varint_decode") }.map_err(|e| format!("dlsym: {e}"))?;
            let n = 500_000usize;
            let mut rng = Rng::new(0x50425F5641523031);
            let mut src = Vec::with_capacity(n * 2);
            for _ in 0..n {
                let p = rng.u32() % 100;
                let v = rng.next();
                let val = if p < 55 { v & 0x7F } else if p < 80 { (v & 0x3FFF) | 0x80 }
                    else if p < 92 { (v & 0x1FFFFF) | 0x4000 } else if p < 97 { (v & 0xFFFFFFF) | 0x200000 }
                    else if p < 99 { (v & 0x7FFFFFFFF) | 0x10000000 } else { v };
                encode_varint(val, &mut src);
            }
            let mut dst = vec![0u64; n];
            let check = unsafe { func(src.as_ptr(), src.len(), dst.as_mut_ptr(), n) };
            if check != src.len() { return Err(format!("varint_decode sanity check failed ({check} != {})", src.len())); }

            std::thread::sleep(Duration::from_millis(80));
            let t0 = Instant::now();
            black_box(unsafe { func(src.as_ptr(), src.len(), dst.as_mut_ptr(), n) });
            let cold_ns = t0.elapsed().as_nanos() as u64;

            for _ in 0..4 { black_box(unsafe { func(src.as_ptr(), src.len(), dst.as_mut_ptr(), n) }); }
            let mut samples = Vec::with_capacity(30);
            for i in 0..30 {
                let s0 = Instant::now();
                let r = unsafe { func(src.as_ptr(), src.len(), dst.as_mut_ptr(), n) };
                samples.push(s0.elapsed().as_nanos() as u64);
                black_box(r ^ dst[i * 997 % n] as usize);
            }
            Ok(summarize(problem, tier, kernel_name, "Mvals/s", (n as f64) / 1e6, cold_ns, samples))
        }
        "u32_intersect" => {
            let func: Symbol<unsafe extern "C" fn(*const u32, usize, *const u32, usize, *mut u32) -> usize> =
                unsafe { lib.get(b"pb_u32_intersect") }.map_err(|e| format!("dlsym: {e}"))?;
            let mut rng = Rng::new(0x50425F5533323031);
            let specs = [(131072usize, 131072usize, 7u32, 7u32), (4096, 262144, 192, 3), (131072, 131072, 180, 180)];
            let mut regs = Vec::new();
            let mut total_elems = 0usize;
            for (n, m, sa, sb) in specs {
                let mut a = vec![0u32; n]; let mut b = vec![0u32; m];
                let mut cur = 1u32 + (rng.u32() % sa);
                for x in &mut a { *x = cur; cur += 1 + (rng.u32() % sa); }
                cur = 1u32 + (rng.u32() % sb);
                for x in &mut b { *x = cur; cur += 1 + (rng.u32() % sb); }
                let out = vec![0u32; n.min(m)];
                total_elems += n + m;
                regs.push((a, b, out));
            }
            std::thread::sleep(Duration::from_millis(80));
            let t0 = Instant::now();
            for (a, b, o) in &mut regs { black_box(unsafe { func(a.as_ptr(), a.len(), b.as_ptr(), b.len(), o.as_mut_ptr()) }); }
            let cold_ns = t0.elapsed().as_nanos() as u64;
            for _ in 0..4 {
                for (a, b, o) in &mut regs { black_box(unsafe { func(a.as_ptr(), a.len(), b.as_ptr(), b.len(), o.as_mut_ptr()) }); }
            }
            let mut samples = Vec::with_capacity(30);
            for _ in 0..30 {
                let s0 = Instant::now();
                let mut sum = 0usize;
                for (a, b, o) in &mut regs { sum += unsafe { func(a.as_ptr(), a.len(), b.as_ptr(), b.len(), o.as_mut_ptr()) }; }
                samples.push(s0.elapsed().as_nanos() as u64);
                black_box(sum);
            }
            Ok(summarize(problem, tier, kernel_name, "Melems/s", (total_elems as f64) / 1e6, cold_ns, samples))
        }
        "q4_gemv" => {
            let func: Symbol<unsafe extern "C" fn(*const u8, *const u8, *mut f32, usize, usize)> =
                unsafe { lib.get(b"pb_q4_gemv") }.map_err(|e| format!("dlsym: {e}"))?;
            let (rows, cols) = (4096usize, 4096usize);
            let nb = cols / 32;
            let mut rng = Rng::new(0x50425F5134473031);
            let mut w = vec![0u8; rows * nb * 18];
            for b in 0..(rows * nb) {
                let sc = ((rng.f64() * 2.0 - 1.0) * 0.12) as f32;
                let h = fp32_to_fp16(sc).to_le_bytes();
                w[b * 18] = h[0]; w[b * 18 + 1] = h[1];
                for j in 0..16 { w[b * 18 + 2 + j] = rng.u32() as u8; }
            }
            let mut x = vec![0u8; nb * 36];
            for b in 0..nb {
                let d = ((rng.f64() * 2.0 - 1.0) * 0.2) as f32;
                x[b * 36..b * 36 + 4].copy_from_slice(&d.to_le_bytes());
                for j in 0..32 { x[b * 36 + 4 + j] = ((rng.u32() % 255) as i32 - 127) as i8 as u8; }
            }
            let mut y = vec![0.0f32; rows];
            let total_bytes = (w.len() + x.len() + y.len() * 4) as f64;

            std::thread::sleep(Duration::from_millis(80));
            let t0 = Instant::now();
            unsafe { func(w.as_ptr(), x.as_ptr(), y.as_mut_ptr(), rows, cols); }
            let cold_ns = t0.elapsed().as_nanos() as u64;
            black_box(y[0]);

            for _ in 0..3 { unsafe { func(w.as_ptr(), x.as_ptr(), y.as_mut_ptr(), rows, cols); } }
            let mut samples = Vec::with_capacity(20);
            for i in 0..20 {
                let s0 = Instant::now();
                unsafe { func(w.as_ptr(), x.as_ptr(), y.as_mut_ptr(), rows, cols); }
                samples.push(s0.elapsed().as_nanos() as u64);
                black_box(y[i % rows]);
            }
            Ok(summarize(problem, tier, kernel_name, "GB/s", total_bytes / 1e9, cold_ns, samples))
        }
        "utf8_validate" => {
            let func: Symbol<unsafe extern "C" fn(*const u8, usize) -> i32> =
                unsafe { lib.get(b"pb_utf8_validate") }.map_err(|e| format!("dlsym: {e}"))?;
            let cap = 2 * 1024 * 1024usize;
            let mut rng = Rng::new(0x50425F5554463831);
            let mut buf = Vec::with_capacity(cap + 16);
            while buf.len() + 4 <= cap {
                let p = rng.u32() % 100;
                let cp = if p < 60 { 32 + (rng.u32() % 95) }
                    else if p < 75 { 0x00C0 + (rng.u32() % 0x0400) }
                    else if p < 95 { 0xAC00 + (rng.u32() % (0xD7A3 - 0xAC00)) }
                    else { 0x1F300 + (rng.u32() % 0x34F) };
                encode_utf8_cp(cp, &mut buf);
            }
            if unsafe { func(buf.as_ptr(), buf.len()) } == 0 {
                return Err("utf8_validate sanity check failed on valid corpus".into());
            }
            std::thread::sleep(Duration::from_millis(80));
            let t0 = Instant::now();
            black_box(unsafe { func(buf.as_ptr(), buf.len()) });
            let cold_ns = t0.elapsed().as_nanos() as u64;
            for _ in 0..4 { black_box(unsafe { func(buf.as_ptr(), buf.len()) }); }
            let mut samples = Vec::with_capacity(30);
            for _ in 0..30 {
                let s0 = Instant::now();
                let r = unsafe { func(buf.as_ptr(), buf.len()) };
                samples.push(s0.elapsed().as_nanos() as u64);
                black_box(r);
            }
            Ok(summarize(problem, tier, kernel_name, "GB/s", (buf.len() as f64) / 1e9, cold_ns, samples))
        }
        "lz4_block_decode" => {
            let func: Symbol<unsafe extern "C" fn(*const u8, usize, *mut u8, usize) -> usize> =
                unsafe { lib.get(b"pb_lz4_block_decode") }.map_err(|e| format!("dlsym: {e}"))?;
            let raw_len = 2 * 1024 * 1024usize;
            let mut raw = Vec::with_capacity(raw_len);
            let mut rng = Rng::new(0x50425F4C5A343031);
            let tpls = [
                "{\"event\":\"burst_sample\",\"sku\":\"apple_m3_pro_arm64\",\"problem\":\"q4_gemv\",\"tier\":\"systems\",\"peak_ns\":",
                "\"cold_ns\":1750834,\"cv_pct\":4.21,\"isa\":[\"AdvSIMD\",\"FEAT_DotProd\",\"FEAT_FP16\"],\"verified\":\"V4\"}\n",
                "{\"event\":\"ab_vote\",\"ratio\":1.142,\"pairs\":20,\"ci95\":[1.12,1.16],\"node\":\"ap-northeast-2\",\"ok\":true}\n",
                "2026-12-30T14:00:00Z INFO peakbench::race champion=apple_m3_pro_neon_sdot8 challenger=rev3 status=promoted\n",
                "{\"payload\":\"0000000000000000\",\"hash\":\"e3b0c44298fc1c149afbf4c8996fb924\",\"seq\":",
            ];
            let mut seq = 1000u32;
            while raw.len() < raw_len {
                let t = tpls[(rng.u32() % 5) as usize].as_bytes();
                let take = t.len().min(raw_len - raw.len());
                raw.extend_from_slice(&t[..take]);
                if raw.len() + 12 < raw_len {
                    let s = format!("{},", seq + (rng.u32() % 97));
                    seq += 3;
                    raw.extend_from_slice(s.as_bytes());
                }
            }
            let comp = lz4_compress_ref(&raw);
            let mut dst = vec![0u8; raw_len];
            let got = unsafe { func(comp.as_ptr(), comp.len(), dst.as_mut_ptr(), raw_len) };
            if got != raw_len || dst != raw {
                return Err("lz4_block_decode sanity check failed".into());
            }
            std::thread::sleep(Duration::from_millis(80));
            let t0 = Instant::now();
            black_box(unsafe { func(comp.as_ptr(), comp.len(), dst.as_mut_ptr(), raw_len) });
            let cold_ns = t0.elapsed().as_nanos() as u64;
            for _ in 0..4 { black_box(unsafe { func(comp.as_ptr(), comp.len(), dst.as_mut_ptr(), raw_len) }); }
            let mut samples = Vec::with_capacity(30);
            for i in 0..30 {
                let s0 = Instant::now();
                let r = unsafe { func(comp.as_ptr(), comp.len(), dst.as_mut_ptr(), raw_len) };
                samples.push(s0.elapsed().as_nanos() as u64);
                black_box(r ^ dst[i * 4093 % raw_len] as usize);
            }
            Ok(summarize(problem, tier, kernel_name, "GB/s", (raw_len as f64) / 1e9, cold_ns, samples))
        }
        other => Err(format!("unknown problem: {other}")),
    }
}
