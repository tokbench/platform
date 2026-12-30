//! Pure-Rust lossless C11 span lexer, balanced-token slice utilities, and preprocessor classifier.
//! Zero external crate dependencies so cross-compilation (including QEMU arches) stays minimal.

use std::collections::HashSet;

pub(super) const PROTECTED_MACROS: &[&str] = &[
    "TOKBENCH_ABI_H",
    "TOKBENCH_ABI_VERSION",
    "PB_EXPORT",
    "PB_Q4_BLOCK_SIZE",
    "PB_LZ4_ERR",
    "TOKBENCH_TARGET_ATTR",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TokenKind {
    Whitespace,
    LineComment,
    BlockComment,
    Preprocessor,
    StringLit,
    CharLit,
    Ident,
    Number,
    Punct,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Token {
    pub(super) kind: TokenKind,
    pub(super) start: usize,
    pub(super) end: usize,
}

impl Token {
    pub(super) fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }

    pub(super) fn is_significant(&self) -> bool {
        !matches!(
            self.kind,
            TokenKind::Whitespace
                | TokenKind::LineComment
                | TokenKind::BlockComment
                | TokenKind::Preprocessor
        )
    }
}

pub(super) fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

pub(super) fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub(super) fn is_c_keyword_or_abi_ident(s: &str) -> bool {
    matches!(
        s,
        "auto"
            | "break"
            | "case"
            | "char"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extern"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "inline"
            | "__inline"
            | "__inline__"
            | "int"
            | "long"
            | "register"
            | "restrict"
            | "__restrict"
            | "__restrict__"
            | "return"
            | "short"
            | "signed"
            | "sizeof"
            | "static"
            | "struct"
            | "switch"
            | "typedef"
            | "union"
            | "unsigned"
            | "void"
            | "volatile"
            | "while"
            | "_Alignas"
            | "_Alignof"
            | "_Atomic"
            | "_Bool"
            | "_Complex"
            | "_Generic"
            | "_Imaginary"
            | "_Noreturn"
            | "_Static_assert"
            | "_Thread_local"
            | "alignas"
            | "alignof"
            | "bool"
            | "true"
            | "false"
            | "NULL"
            | "size_t"
            | "ssize_t"
            | "ptrdiff_t"
            | "intptr_t"
            | "uintptr_t"
            | "int8_t"
            | "uint8_t"
            | "int16_t"
            | "uint16_t"
            | "int32_t"
            | "uint32_t"
            | "int64_t"
            | "uint64_t"
            | "pb_q4_0_block_t"
            | "pb_q8_0_block_t"
            | "pb_fp16_to_fp32"
            | "PB_EXPORT"
            | "PB_Q4_BLOCK_SIZE"
            | "PB_LZ4_ERR"
            | "TOKBENCH_ABI_VERSION"
            | "TOKBENCH_ABI_H"
            | "TOKBENCH_TARGET_ATTR"
    )
}

pub(super) fn lex_c11(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut tokens = Vec::with_capacity(n / 4 + 16);
    let mut i = 0usize;
    let mut at_line_start = true;

    while i < n {
        let b = bytes[i];

        if b.is_ascii_whitespace() {
            let start = i;
            let mut saw_nl = false;
            while i < n && bytes[i].is_ascii_whitespace() {
                if bytes[i] == b'\n' {
                    saw_nl = true;
                }
                i += 1;
            }
            if saw_nl {
                at_line_start = true;
            }
            tokens.push(Token {
                kind: TokenKind::Whitespace,
                start,
                end: i,
            });
            continue;
        }

        if b == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            let start = i;
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            tokens.push(Token {
                kind: TokenKind::LineComment,
                start,
                end: i,
            });
            at_line_start = false;
            continue;
        }

        if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            let mut had_nl = false;
            while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    had_nl = true;
                }
                i += 1;
            }
            i = (i + 2).min(n);
            tokens.push(Token {
                kind: TokenKind::BlockComment,
                start,
                end: i,
            });
            if had_nl {
                at_line_start = false;
            }
            continue;
        }

        if at_line_start && b == b'#' {
            let start = i;
            i = scan_preprocessor(bytes, i);
            tokens.push(Token {
                kind: TokenKind::Preprocessor,
                start,
                end: i,
            });
            at_line_start = false;
            continue;
        }

        at_line_start = false;

        // C11 prefixed string/char literals: u8"...", u"...", U"...", L"...", u'...', U'...', L'...'
        if let Some((kind, next_i)) = scan_prefixed_literal(bytes, i) {
            tokens.push(Token {
                kind,
                start: i,
                end: next_i,
            });
            i = next_i;
            continue;
        }

        if b == b'"' || b == b'\'' {
            let start = i;
            let next_i = scan_quoted(bytes, i + 1, b);
            tokens.push(Token {
                kind: if b == b'"' {
                    TokenKind::StringLit
                } else {
                    TokenKind::CharLit
                },
                start,
                end: next_i,
            });
            i = next_i;
            continue;
        }

        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < n && is_ident_cont(bytes[i]) {
                i += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Ident,
                start,
                end: i,
            });
            continue;
        }

        if b.is_ascii_digit() || (b == b'.' && i + 1 < n && bytes[i + 1].is_ascii_digit()) {
            let start = i;
            i += 1;
            while i < n {
                let c = bytes[i];
                let is_exp_sign =
                    (c == b'+' || c == b'-') && matches!(bytes[i - 1], b'e' | b'E' | b'p' | b'P');
                if is_exp_sign || c.is_ascii_alphanumeric() || c == b'_' || c == b'.' {
                    i += 1;
                } else {
                    break;
                }
            }
            tokens.push(Token {
                kind: TokenKind::Number,
                start,
                end: i,
            });
            continue;
        }

        let start = i;
        let step = punct_width(bytes, i);
        i += step;
        tokens.push(Token {
            kind: TokenKind::Punct,
            start,
            end: i,
        });
    }

    tokens
}

fn scan_quoted(bytes: &[u8], mut i: usize, quote: u8) -> usize {
    let n = bytes.len();
    while i < n {
        if bytes[i] == b'\\' && i + 1 < n {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        if bytes[i] == b'\n' {
            break;
        }
        i += 1;
    }
    i
}

fn scan_prefixed_literal(bytes: &[u8], i: usize) -> Option<(TokenKind, usize)> {
    let n = bytes.len();
    let b = bytes[i];
    if b == b'u' && i + 2 < n && bytes[i + 1] == b'8' && bytes[i + 2] == b'"' {
        return Some((TokenKind::StringLit, scan_quoted(bytes, i + 3, b'"')));
    }
    if matches!(b, b'u' | b'U' | b'L') && i + 1 < n && matches!(bytes[i + 1], b'"' | b'\'') {
        let q = bytes[i + 1];
        let kind = if q == b'"' {
            TokenKind::StringLit
        } else {
            TokenKind::CharLit
        };
        return Some((kind, scan_quoted(bytes, i + 2, q)));
    }
    None
}

fn scan_preprocessor(bytes: &[u8], start: usize) -> usize {
    let n = bytes.len();
    let mut i = start + 1;
    let mut in_block_comment = false;
    let mut in_str = false;
    let mut in_char = false;

    while i < n {
        if in_block_comment {
            if i + 1 < n && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if in_str || in_char {
            let quote = if in_str { b'"' } else { b'\'' };
            if bytes[i] == b'\\' && i + 1 < n {
                i += 2;
            } else if bytes[i] == quote {
                in_str = false;
                in_char = false;
                i += 1;
            } else if bytes[i] == b'\n' {
                break;
            } else {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'\\' && i + 1 < n && bytes[i + 1] == b'\n' {
            i += 2;
            continue;
        }
        if bytes[i] == b'\\' && i + 2 < n && bytes[i + 1] == b'\r' && bytes[i + 2] == b'\n' {
            i += 3;
            continue;
        }
        if bytes[i] == b'\n' {
            break;
        }
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            in_block_comment = true;
            i += 2;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            break;
        }
        if bytes[i] == b'"' {
            in_str = true;
        } else if bytes[i] == b'\'' {
            in_char = true;
        }
        i += 1;
    }
    i
}

fn punct_width(bytes: &[u8], i: usize) -> usize {
    let n = bytes.len();
    if i + 2 < n && matches!(&bytes[i..i + 3], b"..." | b"<<=" | b">>=") {
        3
    } else if i + 1 < n
        && matches!(
            &bytes[i..i + 2],
            b"->" | b"++"
                | b"--"
                | b"<<"
                | b">>"
                | b"<="
                | b">="
                | b"=="
                | b"!="
                | b"&&"
                | b"||"
                | b"##"
                | b"+="
                | b"-="
                | b"*="
                | b"/="
                | b"%="
                | b"&="
                | b"|="
                | b"^="
        )
    {
        2
    } else {
        1
    }
}

/* ---- Balanced-Token & Declarator Slice Helpers ---- */

pub(super) fn skip_balanced_in_slice(
    src: &str,
    toks: &[Token],
    start: usize,
    open: &str,
    close: &str,
) -> usize {
    if start >= toks.len() || toks[start].text(src) != open {
        return start;
    }
    let mut depth = 1usize;
    let mut i = start + 1;
    while i < toks.len() && depth > 0 {
        let s = toks[i].text(src);
        if s == open {
            depth += 1;
        } else if s == close {
            depth -= 1;
        }
        i += 1;
    }
    i
}

pub(super) fn skip_attr_in_slice(src: &str, toks: &[Token], idx: usize) -> Option<usize> {
    if idx >= toks.len() {
        return None;
    }
    let txt = toks[idx].text(src);
    if matches!(
        txt,
        "__attribute__" | "__attribute" | "_Alignas" | "alignas" | "__declspec"
    ) {
        if idx + 1 < toks.len() && toks[idx + 1].text(src) == "(" {
            return Some(skip_balanced_in_slice(src, toks, idx + 1, "(", ")"));
        }
        return Some(idx + 1);
    }
    if txt == "[" && idx + 1 < toks.len() && toks[idx + 1].text(src) == "[" {
        let mut depth = 2usize;
        let mut i = idx + 2;
        while i < toks.len() && depth > 0 {
            match toks[i].text(src) {
                "[" => depth += 1,
                "]" => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        return Some(i);
    }
    None
}

/// Strips trailing attributes at the end of a declarator slice (e.g. `void f(int) __attribute__((hot))`).
pub(super) fn strip_trailing_attrs_len(src: &str, toks: &[Token]) -> usize {
    let mut end = toks.len();
    loop {
        if end >= 2 && toks[end - 1].text(src) == ")" {
            let mut depth = 1usize;
            let mut k = end - 1;
            while k > 0 && depth > 0 {
                k -= 1;
                match toks[k].text(src) {
                    ")" => depth += 1,
                    "(" => depth -= 1,
                    _ => {}
                }
            }
            if depth == 0
                && k > 0
                && matches!(
                    toks[k - 1].text(src),
                    "__attribute__" | "__attribute" | "_Alignas" | "alignas" | "__declspec"
                )
            {
                end = k - 1;
                continue;
            }
        }
        break;
    }
    end
}

pub(super) fn format_c_tokens_compact(src: &str, toks: &[Token]) -> String {
    let mut out = String::new();
    let mut prev: Option<(&str, TokenKind)> = None;
    for t in toks {
        let s = t.text(src);
        let need_space = match prev {
            None => false,
            Some((p, pk)) => {
                if matches!(s, "," | ")" | "]" | ";" | "(") || matches!(p, "(" | "[" | "*") {
                    false
                } else if s == "*" {
                    pk == TokenKind::Ident || pk == TokenKind::Number || p == ")"
                } else {
                    true
                }
            }
        };
        if need_space {
            out.push(' ');
        }
        out.push_str(s);
        prev = Some((s, t.kind));
    }
    out
}

/// Extracts the declared identifier from a single parameter or declarator slice
/// (handles plain declarators, arrays `a[16]`, attributes, and function pointers `(*fn)(...)`).
pub(super) fn extract_declarator_ident(src: &str, toks: &[Token]) -> Option<String> {
    for i in 0..toks.len() {
        if toks[i].text(src) == "("
            && i + 2 < toks.len()
            && toks[i + 1].text(src) == "*"
            && toks[i + 2].kind == TokenKind::Ident
        {
            return Some(toks[i + 2].text(src).to_string());
        }
    }
    let mut idx = 0usize;
    let mut last_ident: Option<String> = None;
    while idx < toks.len() {
        if let Some(next) = skip_attr_in_slice(src, toks, idx) {
            idx = next;
            continue;
        }
        let t = toks[idx];
        let txt = t.text(src);
        if txt == "[" {
            idx = skip_balanced_in_slice(src, toks, idx, "[", "]");
            continue;
        }
        if txt == "(" {
            idx = skip_balanced_in_slice(src, toks, idx, "(", ")");
            continue;
        }
        if t.kind == TokenKind::Ident {
            last_ident = Some(txt.to_string());
        }
        idx += 1;
    }
    last_ident
}

/* ---- Preprocessor Directive Classification ---- */

#[derive(Debug)]
pub(super) struct DefineInfo {
    pub(super) name: String,
    pub(super) params: HashSet<String>,
    pub(super) body_rel_start: usize,
    pub(super) mentions_target: bool,
}

#[derive(Debug)]
pub(super) enum PreprocKind {
    IncludeAbi,
    Define(DefineInfo),
    IfOpen,
    IfBranch,
    IfClose,
    Other,
}

pub(super) fn classify_preprocessor(text: &str) -> PreprocKind {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    if i < n && bytes[i] == b'#' {
        i += 1;
    }
    while i < n && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    let kw_start = i;
    while i < n && is_ident_cont(bytes[i]) {
        i += 1;
    }
    let kw = &text[kw_start..i];
    match kw {
        "include" => {
            if text[i..].trim().starts_with("\"tokbench_abi.h\"") {
                PreprocKind::IncludeAbi
            } else {
                PreprocKind::Other
            }
        }
        "if" | "ifdef" | "ifndef" => PreprocKind::IfOpen,
        "else" | "elif" => PreprocKind::IfBranch,
        "endif" => PreprocKind::IfClose,
        "define" => parse_define_directive(text, i),
        _ => PreprocKind::Other,
    }
}

fn parse_define_directive(text: &str, mut i: usize) -> PreprocKind {
    let bytes = text.as_bytes();
    let n = bytes.len();
    while i < n && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    let name_start = i;
    if i < n && is_ident_start(bytes[i]) {
        i += 1;
        while i < n && is_ident_cont(bytes[i]) {
            i += 1;
        }
    } else {
        return PreprocKind::Other;
    }
    let name = text[name_start..i].to_string();
    let mut params = HashSet::new();
    // Function-like macro iff `(` immediately follows macro name with NO whitespace
    if i < n && bytes[i] == b'(' {
        i += 1;
        while i < n && bytes[i] != b')' {
            if is_ident_start(bytes[i]) {
                let ps = i;
                i += 1;
                while i < n && is_ident_cont(bytes[i]) {
                    i += 1;
                }
                params.insert(text[ps..i].to_string());
            } else {
                i += 1;
            }
        }
        if i < n && bytes[i] == b')' {
            i += 1;
        }
    }
    let body_rel_start = i;
    let body = &text[body_rel_start..];
    let body_toks = lex_c11(body);
    let mut mentions_target = false;
    for j in 0..body_toks.len() {
        if body_toks[j].kind == TokenKind::Ident
            && body_toks[j].text(body) == "target"
            && let Some(next) = body_toks[j + 1..].iter().find(|t| t.is_significant())
            && next.text(body) == "("
        {
            mentions_target = true;
            break;
        }
    }
    PreprocKind::Define(DefineInfo {
        name,
        params,
        body_rel_start,
        mentions_target,
    })
}
