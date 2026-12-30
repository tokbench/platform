/// Pure V0 static security auditor for C11 Systems & Safe Rust kernels (mirrors scripts/ci_verify.py).

pub fn strip_c_like_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0usize;
    let mut in_str = false;
    let mut in_char = false;
    while i < n {
        if in_str {
            out.push(bytes[i] as char);
            if bytes[i] == b'\\' && i + 1 < n {
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if in_char {
            out.push(bytes[i] as char);
            if bytes[i] == b'\\' && i + 1 < n {
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if bytes[i] == b'\'' {
                in_char = false;
            }
            i += 1;
            continue;
        }
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }
        if bytes[i] == b'"' {
            in_str = true;
        } else if bytes[i] == b'\'' {
            in_char = true;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn contains_word(haystack: &str, word: &str) -> bool {
    let hb = haystack.as_bytes();
    let wb = word.as_bytes();
    if wb.is_empty() || wb.len() > hb.len() {
        return false;
    }
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(word) {
        let abs = start + pos;
        let left_ok = abs == 0 || !is_ident(hb[abs - 1]);
        let right = abs + wb.len();
        let right_ok = right == hb.len() || !is_ident(hb[right]);
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn contains_call(haystack: &str, func: &str) -> bool {
    let hb = haystack.as_bytes();
    let fb = func.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(func) {
        let abs = start + pos;
        if abs == 0 || !is_ident(hb[abs - 1]) {
            let mut j = abs + fb.len();
            while j < hb.len() && hb[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < hb.len() && hb[j] == b'(' {
                return true;
            }
        }
        start = abs + 1;
    }
    false
}

fn strip_line_continuations(src: &str) -> String {
    src.replace("\\\r\n", "").replace("\\\n", "")
}

fn collapse_rust_colons(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    while i < n {
        if i + 1 < n && bytes[i] == b':' && bytes[i + 1] == b':' {
            while out.ends_with([' ', '\t']) {
                out.pop();
            }
            out.push_str("::");
            i += 2;
            while i < n && (bytes[i] == b' ' || bytes[i] == b'\t') {
                i += 1;
            }
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

pub fn audit_c(src: &str) -> Vec<String> {
    let spliced = strip_line_continuations(src);
    let cleaned = strip_c_like_comments(&spliced);
    let mut errs = Vec::new();

    for line in cleaned.lines() {
        let st = line.trim();
        if st.starts_with('#') {
            if st.contains("include_next") || st.contains("embed") {
                errs.push(format!("Banned preprocessor directive: `{st}`"));
            }
            if st.contains("pragma") {
                errs.push(format!("Banned `#pragma` directive in Systems kernel: `{st}`"));
            }
            if st.contains("define") && st.contains("##") {
                errs.push(format!("Token-pasting `##` in macro forbidden (anti-evasion): `{st}`"));
            }
            if st.contains("include") {
                for h in [
                    "stdio.h", "stdlib.h", "unistd.h", "fcntl.h", "dlfcn.h", "pthread.h",
                    "signal.h", "time.h", "sys/", "windows.h", "winsock2.h", "process.h",
                    "io.h", "direct.h", "syscall.h", "linux/", "mach/", "stdatomic.h",
                    "threads.h", "setjmp.h", "omp.h", "dispatch/", "execinfo.h", "ucontext.h",
                ] {
                    if st.contains(&format!("<{h}")) || st.contains(&format!("\"{h}")) {
                        errs.push(format!("Banned system/IO/timing/threading header: `{st}`"));
                    }
                }
                if st.contains("reference.h") {
                    errs.push(format!("Banned reference.h include: `{st}`"));
                }
            }
        }
        if contains_word(st, "static")
            && !st.starts_with("static inline ")
            && !contains_word(st, "const")
            && !st.contains('(')
        {
            errs.push(format!(
                "Mutable static variable forbidden: `{}`",
                &st[..st.len().min(60)]
            ));
        }
        if contains_word(st, "extern") && !st.contains("extern \"C\"") {
            errs.push(format!(
                "Manual `extern` linkage declaration forbidden in Systems kernel: `{}`",
                &st[..st.len().min(60)]
            ));
        }
    }

    if contains_word(&cleaned, "_Pragma") {
        errs.push("Banned `_Pragma(...)` operator in Systems kernel".into());
    }
    for tls in ["_Thread_local", "__thread", "thread_local"] {
        if contains_word(&cleaned, tls) {
            errs.push(format!("Thread-local mutable state forbidden: `{tls}`"));
        }
    }

    for call in [
        "system", "popen", "fork", "execl", "execlp", "execle", "execv", "execvp", "execve",
        "dlopen", "dlsym", "mmap", "mprotect", "fopen", "open", "read", "write", "socket",
        "connect", "syscall", "malloc", "calloc", "realloc", "free", "aligned_alloc",
        "posix_memalign", "VirtualAlloc", "VirtualProtect", "LoadLibraryA", "LoadLibraryW",
        "GetProcAddress", "CreateThread", "pthread_create", "setjmp", "longjmp", "exit",
        "_exit", "abort",
    ] {
        if contains_call(&cleaned, call) {
            errs.push(format!("Banned syscall/IO/alloc/thread call: `{call}(...)`"));
        }
    }
    for timer in [
        "clock_gettime",
        "gettimeofday",
        "mach_absolute_time",
        "mach_continuous_time",
        "QueryPerformanceCounter",
        "__rdtsc",
        "rdtsc",
    ] {
        if contains_word(&cleaned, timer) {
            errs.push(format!("Banned timer access: `{timer}`"));
        }
    }
    for asm_kw in ["__asm__", "__asm", "asm"] {
        if contains_call(&cleaned, asm_kw)
            || cleaned.contains(&format!("{asm_kw} volatile"))
            || cleaned.contains(&format!("{asm_kw} __volatile__"))
        {
            errs.push("Inline assembly forbidden in Systems tier".into());
            break;
        }
    }
    if cleaned.contains("__attribute__") {
        for bad_attr in ["constructor", "destructor", "ifunc", "alias", "section", "naked"] {
            if contains_word(&cleaned, bad_attr) {
                errs.push(format!("Banned `__attribute__(({bad_attr}))` in Systems kernel"));
            }
        }
    }
    errs
}

pub fn audit_rust(src: &str) -> Vec<String> {
    let stripped = strip_c_like_comments(src);
    let cleaned = collapse_rust_colons(&stripped);
    let mut errs = Vec::new();
    if !src.contains("#![forbid(unsafe_code)]") {
        errs.push("Safe Rust kernel must declare `#![forbid(unsafe_code)]` at crate root".into());
    }
    if contains_word(&cleaned, "unsafe") {
        errs.push("`unsafe` keyword forbidden in Safe Rust tier".into());
    }
    for mod_path in [
        "std::fs",
        "std::net",
        "std::process",
        "std::time",
        "std::env",
        "std::os",
        "std::ffi",
        "std::io",
        "std::path",
        "std::thread",
        "std::sync",
        "std::ptr",
        "core::ptr",
    ] {
        if cleaned.contains(mod_path) {
            errs.push(format!("Banned std I/O/OS/time/thread module: `{mod_path}`"));
        }
    }
    if cleaned.contains("std::{") {
        errs.push("Grouped `std::{...}` imports forbidden in Safe kernel (import explicit safe items only)".into());
    }
    if cleaned.contains("extern \"") || cleaned.contains("extern crate") {
        errs.push(
            "Direct `extern` blocks/crates forbidden in Safe Rust kernel (provided by frozen bridge)"
                .into(),
        );
    }
    for macro_or_attr in [
        "thread_local!",
        "include_str!",
        "include_bytes!",
        "env!",
        "option_env!",
        "no_mangle",
        "export_name",
        "link_section",
        "#[link(",
        "#[used]",
    ] {
        if cleaned.contains(macro_or_attr) {
            errs.push(format!("Banned Safe Rust macro/attribute: `{macro_or_attr}`"));
        }
    }
    for global in [
        "OnceLock",
        "LazyLock",
        "Mutex",
        "RwLock",
        "Atomic",
        "RefCell",
        "UnsafeCell",
        "Cell",
        "Once",
    ] {
        let matched = if global == "Atomic" {
            cleaned.contains("Atomic")
        } else {
            contains_word(&cleaned, global)
        };
        if matched {
            errs.push(format!("Mutable global/interior-mutability state forbidden in Safe kernel: `{global}`"));
        }
    }
    errs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_strip_and_static_audit_c() {
        let ok_code = r#"
            // tokbench-meta: target=sku:x arch=arm64 requires=neon tier=systems model=m author=@a
            #include "tokbench_abi.h"
            /* static int not_real_global = 1; system("nope"); */
            static const uint8_t TBL[4] = {1,2,3,4};
            int pb_utf8_validate(const uint8_t *s, size_t n) { return (int)(n == 0 || s != 0); }
        "#;
        assert!(audit_c(ok_code).is_empty());

        let bad_code = r#"
            #include <stdio.h>
            static int leaked = 0;
            int f(void) { system("ls"); return __rdtsc(); }
        "#;
        let errs = audit_c(bad_code);
        assert!(errs.len() >= 4, "expected >=4 errors, got: {errs:?}");
    }

    #[test]
    fn static_audit_rust_catches_unsafe() {
        let ok_rs = "#![forbid(unsafe_code)]\npub fn utf8_validate(s: &[u8]) -> bool { core::str::from_utf8(s).is_ok() }\n";
        assert!(audit_rust(ok_rs).is_empty());

        let bad_rs = "pub fn f() { unsafe { std::process::exit(0); } }";
        let errs = audit_rust(bad_rs);
        assert!(errs.len() >= 3, "expected >=3 errors, got: {errs:?}");
    }

    #[test]
    fn red_team_anticheat_evasion_attempts_blocked() {
        // C: backslash line-splice, token-pasting, extern syscall, OpenMP pragma, thread-local
        let evasive_c = r#"
            #define JOIN(a,b) a##b
            #pragma omp parallel
            extern int clock_gettime(int, void *);
            _Thread_local int memo = 0;
            int f(void) { return sys\
tem("id"); }
        "#;
        let cerrs = audit_c(evasive_c);
        assert!(cerrs.len() >= 5, "expected >=5 C red-team catches, got: {cerrs:?}");

        // Safe Rust: safe multithreading, safe thread_local memoization, whitespace-split path, include_str!
        let evasive_rs = r#"
            #![forbid(unsafe_code)]
            thread_local! { static CACHE: core::cell::RefCell<usize> = core::cell::RefCell::new(0); }
            pub fn f() { let _ = std :: thread::spawn(|| {}); let _ = include_str!("/etc/hosts"); }
        "#;
        let rerrs = audit_rust(evasive_rs);
        assert!(rerrs.len() >= 4, "expected >=4 Rust red-team catches, got: {rerrs:?}");
    }
}
