//! Penyorotan sintaks sederhana berbasis token, per baris, dengan status komentar blok.

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum Tok {
    Text,
    Kw,
    Ty,
    Str,
    Com,
    Num,
    Pre,
}

pub struct Lang {
    pub name: &'static str,
    exts: &'static [&'static str],
    kw: &'static [&'static str],
    ty: &'static [&'static str],
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [u8],
    pre: bool,
    rust_char: bool,
    ci: bool,
}

const C_KW: &[&str] = &["if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue", "return", "goto", "sizeof", "typedef", "struct", "union", "enum", "static", "extern", "const", "volatile", "inline", "register", "class", "public", "private", "protected", "virtual", "template", "typename", "namespace", "using", "new", "delete", "this", "try", "catch", "throw", "operator", "nullptr", "true", "false", "NULL", "auto", "constexpr", "override", "friend"];
const C_TY: &[&str] = &["void", "char", "short", "int", "long", "float", "double", "signed", "unsigned", "bool", "size_t", "ssize_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t", "int32_t", "int64_t", "FILE", "std", "string"];
const RS_KW: &[&str] = &["as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while"];
const RS_TY: &[&str] = &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str", "String", "Vec", "Option", "Result", "Box", "Some", "None", "Ok", "Err"];
const PY_KW: &[&str] = &["and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "True", "False", "None", "self"];
const PY_TY: &[&str] = &["int", "float", "str", "bytes", "list", "dict", "set", "tuple", "bool", "object", "print", "len", "range", "open"];
const SH_KW: &[&str] = &["if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "return", "exit", "local", "export", "readonly", "shift", "set", "unset", "break", "continue", "trap", "source"];
const SH_TY: &[&str] = &["echo", "printf", "read", "cd", "test", "eval", "exec"];
const JS_KW: &[&str] = &["break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "export", "extends", "finally", "for", "function", "if", "import", "in", "instanceof", "let", "new", "return", "super", "switch", "this", "throw", "try", "typeof", "var", "void", "while", "with", "yield", "async", "await", "of", "true", "false", "null", "undefined", "from", "interface", "type", "enum", "implements", "public", "private", "readonly"];
const JS_TY: &[&str] = &["Array", "Object", "String", "Number", "Boolean", "Promise", "Map", "Set", "console", "window", "document", "JSON", "Math", "string", "number", "boolean", "any"];
const GO_KW: &[&str] = &["break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var", "true", "false", "nil", "iota"];
const GO_TY: &[&str] = &["bool", "byte", "error", "float32", "float64", "int", "int8", "int16", "int32", "int64", "rune", "string", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "make", "len", "append", "new", "panic"];
const JAVA_KW: &[&str] = &["abstract", "assert", "break", "case", "catch", "class", "continue", "default", "do", "else", "enum", "extends", "final", "finally", "for", "if", "implements", "import", "instanceof", "interface", "native", "new", "package", "private", "protected", "public", "return", "static", "super", "switch", "synchronized", "this", "throw", "throws", "try", "volatile", "while", "true", "false", "null", "var", "fun", "val", "object", "when"];
const JAVA_TY: &[&str] = &["boolean", "byte", "char", "double", "float", "int", "long", "short", "void", "String", "Integer", "List", "Map", "Object"];
const PHP_KW: &[&str] = &["abstract", "and", "array", "as", "break", "case", "catch", "class", "clone", "const", "continue", "declare", "default", "do", "echo", "else", "elseif", "empty", "endif", "endforeach", "endwhile", "extends", "final", "finally", "fn", "for", "foreach", "function", "global", "if", "implements", "include", "include_once", "instanceof", "interface", "isset", "list", "match", "namespace", "new", "or", "print", "private", "protected", "public", "require", "require_once", "return", "static", "switch", "throw", "trait", "try", "unset", "use", "var", "while", "yield", "true", "false", "null", "TRUE", "FALSE", "NULL", "self", "parent"];
const PHP_TY: &[&str] = &["int", "float", "string", "bool", "void", "mixed", "object", "callable", "iterable"];
const LUA_KW: &[&str] = &["and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while"];
const SQL_KW: &[&str] = &["select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create", "table", "drop", "alter", "add", "index", "primary", "key", "foreign", "references", "join", "left", "right", "inner", "outer", "on", "group", "by", "order", "having", "limit", "offset", "and", "or", "not", "null", "is", "in", "as", "distinct", "union", "all", "exists", "default", "unique", "view", "begin", "commit", "rollback", "like", "between", "case", "when", "then", "else", "end"];
const SQL_TY: &[&str] = &["int", "integer", "bigint", "smallint", "tinyint", "varchar", "char", "text", "date", "datetime", "timestamp", "float", "double", "decimal", "boolean", "blob"];
const CSS_KW: &[&str] = &["important", "media", "import", "font-face", "keyframes"];

macro_rules! lang {
    ($name:expr, $exts:expr, $kw:expr, $ty:expr, $line:expr, $block:expr, $q:expr) => {
        Lang { name: $name, exts: $exts, kw: $kw, ty: $ty, line: $line, block: $block, quotes: $q, pre: false, rust_char: false, ci: false }
    };
}

pub static PLAIN: Lang = lang!("Teks", &[], &[], &[], &[], None, &[]);
static LANGS: &[Lang] = &[
    Lang { pre: true, ..lang!("C/C++", &["c", "h", "cc", "cpp", "cxx", "hpp", "hh", "ino"], C_KW, C_TY, &["//"], Some(("/*", "*/")), b"\"'") },
    Lang { rust_char: true, ..lang!("Rust", &["rs"], RS_KW, RS_TY, &["//"], Some(("/*", "*/")), b"\"'") },
    lang!("Python", &["py", "pyw"], PY_KW, PY_TY, &["#"], None, b"\"'"),
    lang!("Shell", &["sh", "bash", "ash", "zsh", "profile", "bashrc", "start", "stop", "initd", "APKBUILD"], SH_KW, SH_TY, &["#"], None, b"\"'"),
    lang!("JavaScript", &["js", "mjs", "cjs", "ts", "tsx", "jsx", "json"], JS_KW, JS_TY, &["//"], Some(("/*", "*/")), b"\"'`"),
    lang!("Go", &["go"], GO_KW, GO_TY, &["//"], Some(("/*", "*/")), b"\"'`"),
    lang!("Java/Kotlin", &["java", "kt", "kts", "cs"], JAVA_KW, JAVA_TY, &["//"], Some(("/*", "*/")), b"\"'"),
    lang!("PHP", &["php", "phtml", "inc"], PHP_KW, PHP_TY, &["//", "#"], Some(("/*", "*/")), b"\"'"),
    lang!("Lua", &["lua"], LUA_KW, &[], &["--"], None, b"\"'"),
    Lang { ci: true, ..lang!("SQL", &["sql"], SQL_KW, SQL_TY, &["--", "#"], Some(("/*", "*/")), b"\"'`") },
    lang!("HTML/XML", &["html", "htm", "xml", "svg", "xhtml", "ui", "glade"], &[], &[], &[], Some(("<!--", "-->")), b"\"'"),
    lang!("CSS", &["css", "scss", "less"], CSS_KW, &[], &[], Some(("/*", "*/")), b"\"'"),
    lang!("Konfigurasi", &["conf", "cfg", "ini", "toml", "yaml", "yml", "txt.cfg", "desktop", "service", "mk", "cmake", "Makefile", "makefile", "Dockerfile"], &[], &[], &["#", ";"], None, b"\"'"),
];

pub fn detect(name: &str) -> &'static Lang {
    let base = name.rsplit('/').next().unwrap_or(name);
    let ext = base.rsplit_once('.').map(|(_, e)| e).unwrap_or(base);
    LANGS.iter().find(|l| l.exts.iter().any(|e| e.eq_ignore_ascii_case(ext) || *e == base)).unwrap_or(&PLAIN)
}

/// Deteksi dari baris shebang bila ekstensi tidak dikenali.
pub fn detect_shebang(first: &[u8]) -> Option<&'static Lang> {
    if !first.starts_with(b"#!") {
        return None;
    }
    let s = String::from_utf8_lossy(first);
    let pick = |n: &str| LANGS.iter().find(|l| l.name == n);
    if s.contains("python") { pick("Python") } else if s.contains("sh") { pick("Shell") } else if s.contains("node") { pick("JavaScript") } else if s.contains("lua") { pick("Lua") } else if s.contains("php") { pick("PHP") } else { None }
}

pub fn all() -> impl Iterator<Item = &'static Lang> {
    std::iter::once(&PLAIN).chain(LANGS.iter())
}

impl Lang {
    /// Token komentar baris (untuk Komentari baris), bila ada.
    pub fn comment(&self) -> Option<&'static str> {
        self.line.first().copied()
    }
    pub fn has_block(&self) -> bool {
        self.block.is_some()
    }
    pub fn plain(&self) -> bool {
        std::ptr::eq(self, &PLAIN)
    }
    /// Isi `out` dengan satu Tok per byte. `state` = 1 bila baris dimulai di dalam komentar blok.
    /// Mengembalikan status di akhir baris.
    pub fn line(&self, s: &[u8], state: u8, out: &mut Vec<Tok>) -> u8 {
        out.clear();
        out.resize(s.len(), Tok::Text);
        if self.plain() {
            return 0;
        }
        let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
        let mut i = 0;
        let mut st = state;
        if self.pre {
            let t = s.iter().position(|&b| b != b' ' && b != b'\t').unwrap_or(s.len());
            if st == 0 && s.get(t) == Some(&b'#') {
                // Direktif praprosesor: warnai sampai komentar.
                let mut j = t;
                while j < s.len() && !s[j..].starts_with(b"//") && !s[j..].starts_with(b"/*") {
                    out[j] = Tok::Pre;
                    j += 1;
                }
                i = j;
            }
        }
        while i < s.len() {
            if st == 1 {
                let (_, end) = self.block.unwrap();
                let end = end.as_bytes();
                match find(&s[i..], end) {
                    Some(p) => {
                        out[i..i + p + end.len()].fill(Tok::Com);
                        i += p + end.len();
                        st = 0;
                    }
                    None => {
                        out[i..].fill(Tok::Com);
                        return 1;
                    }
                }
                continue;
            }
            let rest = &s[i..];
            if self.line.iter().any(|c| rest.starts_with(c.as_bytes())) && !(rest[0] == b'#' && self.name == "PHP" && rest.starts_with(b"#[")) {
                out[i..].fill(Tok::Com);
                return 0;
            }
            if let Some((start, _)) = self.block {
                if rest.starts_with(start.as_bytes()) {
                    out[i..i + start.len()].fill(Tok::Com);
                    i += start.len();
                    st = 1;
                    continue;
                }
            }
            let b = s[i];
            if self.quotes.contains(&b) {
                if b == b'\'' && self.rust_char {
                    let is_char = s.get(i + 1) == Some(&b'\\') || {
                        let n = s.get(i + 1).map(|&c| utf8_len(c)).unwrap_or(1);
                        s.get(i + 1 + n) == Some(&b'\'')
                    };
                    if !is_char {
                        // Lifetime: 'a
                        let mut j = i + 1;
                        while j < s.len() && ident(s[j]) {
                            j += 1;
                        }
                        out[i..j].fill(Tok::Ty);
                        i = j;
                        continue;
                    }
                }
                let mut j = i + 1;
                while j < s.len() && s[j] != b {
                    j += if s[j] == b'\\' { 2 } else { 1 };
                }
                let j = (j + 1).min(s.len());
                out[i..j].fill(Tok::Str);
                i = j;
                continue;
            }
            if b.is_ascii_digit() {
                let mut j = i;
                while j < s.len() && (s[j].is_ascii_alphanumeric() || s[j] == b'.' || s[j] == b'_') {
                    j += 1;
                }
                out[i..j].fill(Tok::Num);
                i = j;
                continue;
            }
            if ident(b) || (b == b'$' && self.name == "PHP") {
                let mut j = i + 1;
                while j < s.len() && ident(s[j]) {
                    j += 1;
                }
                let w = &s[i..j];
                let hit = |list: &[&str]| {
                    if self.ci { list.iter().any(|k| k.as_bytes().eq_ignore_ascii_case(w)) } else { list.iter().any(|k| k.as_bytes() == w) }
                };
                if hit(self.kw) {
                    out[i..j].fill(Tok::Kw);
                } else if hit(self.ty) || (self.rust_char && s.get(j) == Some(&b'!')) {
                    out[i..j].fill(Tok::Ty);
                }
                i = j;
                continue;
            }
            i += 1;
        }
        st
    }
}

pub fn utf8_len(b: u8) -> usize {
    match b {
        0xf0..=0xff => 4,
        0xe0..=0xef => 3,
        0xc0..=0xdf => 2,
        _ => 1,
    }
}

pub fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    let f = n[0];
    let mut i = 0;
    while i + n.len() <= h.len() {
        match h[i..=h.len() - n.len()].iter().position(|&b| b == f) {
            Some(p) => {
                i += p;
                if &h[i..i + n.len()] == n {
                    return Some(i);
                }
                i += 1;
            }
            None => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rust_line() {
        let l = detect("a.rs");
        let mut o = vec![];
        let s = b"fn f<'a>(c: char) { let x = 'y'; /* k";
        let st = l.line(s, 0, &mut o);
        assert_eq!(st, 1);
        assert!(o[0] == Tok::Kw && o[1] == Tok::Kw);
        assert_eq!(o[5], Tok::Ty);
        let q = s.iter().position(|&b| b == b'y').unwrap();
        assert_eq!(o[q], Tok::Str);
        assert_eq!(*o.last().unwrap(), Tok::Com);
        let st = l.line(b"x */ y", 1, &mut o);
        assert_eq!(st, 0);
        assert_eq!(o[0], Tok::Com);
        assert_eq!(o[5], Tok::Text);
    }
}
