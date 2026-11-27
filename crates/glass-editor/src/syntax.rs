//! Syntax colouring: a small line-by-line tokenizer. Each line is coloured given the state the previous one left
//! (inside a block comment or a multi-line string), so only the lines on screen are ever coloured.
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Comment,
    Keyword,
    /// Types, tags, headings.
    Type,
    String,
    Number,
    /// Calls, keys, attributes.
    Function,
    /// Macros, decorators, preprocessor lines, variables in shells.
    Meta,
    Punct,
}

/// What a line leaves open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Normal,
    Block,
    /// A multi-line string ended by this quote (`triple`: three of them).
    Quoted { quote: char, triple: bool },
    /// Inside a Markdown fenced code block.
    Fence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flavor {
    Code,
    Markup,
    Markdown,
    /// `key = value` files: TOML, INI, YAML.
    Config,
    Plain,
}

#[derive(Debug)]
pub struct Language {
    pub name: &'static str,
    /// File name endings (without the dot) or whole file names.
    ends: &'static [&'static str],
    flavor: Flavor,
    pub line_comment: &'static str,
    block: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    /// Quotes whose strings may span lines.
    long_quotes: &'static str,
    triple: bool,
    keywords: &'static str,
    types: &'static str,
}

macro_rules! lang {
    ($name:expr, $ends:expr, $flavor:ident, $line:expr, $block:expr, $quotes:expr, $long:expr, $triple:expr, $kw:expr, $ty:expr) => {
        Language { name: $name, ends: $ends, flavor: Flavor::$flavor, line_comment: $line, block: $block, quotes: $quotes, long_quotes: $long, triple: $triple, keywords: $kw, types: $ty }
    };
}
const C_BLOCK: Option<(&str, &str)> = Some(("/*", "*/"));
const HTML_BLOCK: Option<(&str, &str)> = Some(("<!--", "-->"));

pub static LANGUAGES: [Language; 18] = [
    lang!("Plain Text", &["txt", "log"], Plain, "", None, "", "", false, "", ""),
    lang!("Rust", &["rs"], Code, "//", C_BLOCK, "\"", "\"", false, "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while yield", "bool char str u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize f32 f64 String Vec Option Result Box Some None Ok Err"),
    lang!("Python", &["py", "pyw", "pyi"], Code, "#", None, "\"'", "", true, "and as assert async await break case class continue def del elif else except False finally for from global if import in is lambda match None nonlocal not or pass raise return True try while with yield", "int float str bool list dict set tuple bytes object self"),
    lang!("JavaScript", &["js", "mjs", "cjs", "jsx"], Code, "//", C_BLOCK, "\"'`", "`", false, "async await break case catch class const continue debugger default delete do else export extends false finally for from function if import in instanceof let new null of return static super switch this throw true try typeof undefined var void while with yield", "Array Boolean Date Error JSON Map Math Number Object Promise RegExp Set String Symbol console window document"),
    lang!("TypeScript", &["ts", "tsx", "mts", "cts"], Code, "//", C_BLOCK, "\"'`", "`", false, "abstract any as asserts async await break case catch class const continue debugger declare default delete do else enum export extends false finally for from function if implements import in infer instanceof interface is keyof let namespace new null of private protected public readonly return static super switch this throw true try type typeof undefined var void while with yield", "string number boolean object never unknown Array Map Set Promise Record Partial"),
    lang!("C / C++", &["c", "h", "cpp", "cc", "cxx", "hpp", "hh", "ino", "glsl", "wgsl"], Code, "//", C_BLOCK, "\"'", "", false, "alignas alignof auto break case catch class const constexpr continue default delete do else enum explicit extern false for friend goto if inline namespace new noexcept nullptr operator private protected public return sizeof static struct switch template this throw true try typedef typename union using virtual volatile while fn let var", "bool char double float int long short signed unsigned void size_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t std string vector vec2 vec3 vec4 mat4 f32 u32 i32"),
    lang!("Java / Kotlin / C#", &["java", "kt", "kts", "cs"], Code, "//", C_BLOCK, "\"'", "", false, "abstract as async await base break case catch class const continue data default do else enum extends false final finally for foreach fun if implements import in instanceof interface internal is namespace new null object override package private protected public readonly return sealed static super switch this throw throws true try using val var virtual void when while", "boolean byte char double float int long short String Int Long Boolean List Map var string bool decimal"),
    lang!("Go", &["go"], Code, "//", C_BLOCK, "\"'`", "`", false, "break case chan const continue default defer else fallthrough false for func go goto if import interface map nil package range return select struct switch true type var", "bool byte complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string uint uint8 uint16 uint32 uint64 uintptr any"),
    lang!("Lua", &["lua"], Code, "--", Some(("--[[", "]]")), "\"'", "", false, "and break do else elseif end false for function goto if in local nil not or repeat return then true until while", "string table math io os coroutine"),
    lang!("Shell", &["sh", "bash", "zsh", "fish", "PKGBUILD", ".bashrc", ".zshrc", ".profile", ".bash_profile"], Code, "#", None, "\"'", "\"'", false, "case do done elif else esac fi for function if in local return select then until while export set unset readonly shift source alias", "echo cd test printf read exit eval exec"),
    lang!("SQL", &["sql"], Code, "--", C_BLOCK, "'\"", "", false, "add all alter and as asc between by case check column constraint create database default delete desc distinct drop else end exists foreign from full group having in index inner insert into is join key left like limit not null on or order outer primary references right select set table then union unique update values view when where SELECT FROM WHERE INSERT INTO VALUES UPDATE SET DELETE CREATE TABLE DROP ALTER JOIN LEFT RIGHT INNER ON GROUP BY ORDER LIMIT AND OR NOT NULL PRIMARY KEY", "int integer varchar text boolean date timestamp INTEGER TEXT VARCHAR"),
    lang!("JSON", &["json", "jsonc", "json5"], Code, "//", C_BLOCK, "\"", "", false, "true false null", ""),
    lang!("TOML", &["toml", "Cargo.lock"], Config, "#", None, "\"'", "", true, "true false", ""),
    lang!("YAML", &["yml", "yaml"], Config, "#", None, "\"'", "", false, "true false null yes no on off", ""),
    lang!("INI / Config", &["ini", "conf", "cfg", "desktop", "service", "list", "env", "gitconfig", ".gitignore", "properties"], Config, "#", None, "\"'", "", false, "true false yes no", ""),
    lang!("HTML / XML", &["html", "htm", "xml", "svg", "xhtml", "vue", "svelte"], Markup, "<!--", HTML_BLOCK, "\"'", "", false, "", ""),
    lang!("CSS", &["css", "scss", "less"], Code, "/*", C_BLOCK, "\"'", "", false, "important media keyframes import supports from to", "px em rem vh vw auto none block flex grid inline absolute relative fixed"),
    lang!("Markdown", &["md", "markdown", "mdown", "mkd", "README"], Markdown, "<!--", HTML_BLOCK, "", "", false, "", ""),
];

impl Language {
    pub fn plain() -> &'static Language {
        &LANGUAGES[0]
    }
    /// By file name, else by a `#!` first line.
    pub fn of(path: &Path, first_line: &str) -> &'static Language {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        if let Some(l) = LANGUAGES.iter().find(|l| l.ends.contains(&name)) {
            return l;
        }
        if let Some(l) = ext.and_then(|e| LANGUAGES.iter().find(|l| l.ends.contains(&e.as_str()))) {
            return l;
        }
        if let Some(rest) = first_line.strip_prefix("#!") {
            let by = if rest.contains("python") { "Python" } else if rest.contains("node") { "JavaScript" } else if rest.contains("lua") { "Lua" } else { "Shell" };
            return LANGUAGES.iter().find(|l| l.name == by).unwrap_or(Language::plain());
        }
        Language::plain()
    }
    /// The comment pair Ctrl+/ uses.
    pub fn comment(&self) -> Option<(String, String)> {
        if let Some((open, close)) = self.block.filter(|_| matches!(self.flavor, Flavor::Markup | Flavor::Markdown) || self.name == "CSS") {
            return Some((open.into(), close.into()));
        }
        (!self.line_comment.is_empty()).then(|| (self.line_comment.into(), String::new()))
    }
    pub fn is_markdown(&self) -> bool {
        self.flavor == Flavor::Markdown
    }

    /// Colour one line: byte ranges that cover it in order, and the state it leaves.
    pub fn highlight(&self, line: &str, state: State) -> (Vec<(std::ops::Range<usize>, Kind)>, State) {
        let mut out: Vec<(std::ops::Range<usize>, Kind)> = vec![];
        let mut push = |r: std::ops::Range<usize>, k: Kind| {
            if r.is_empty() {
                return;
            }
            match out.last_mut() {
                Some(l) if l.1 == k && l.0.end == r.start => l.0.end = r.end,
                _ => out.push((r, k)),
            }
        };
        if self.flavor == Flavor::Plain || line.len() > 20_000 {
            push(0..line.len(), Kind::Text);
            return (out, state);
        }
        if self.flavor == Flavor::Markdown {
            let t = line.trim_start();
            let fence = t.starts_with("```") || t.starts_with("~~~");
            if state == State::Fence {
                push(0..line.len(), if fence { Kind::Meta } else { Kind::String });
                return (out, if fence { State::Normal } else { State::Fence });
            }
            if fence {
                push(0..line.len(), Kind::Meta);
                return (out, State::Fence);
            }
            if t.starts_with('#') {
                push(0..line.len(), Kind::Type);
                return (out, State::Normal);
            }
            if t.starts_with('>') {
                push(0..line.len(), Kind::Comment);
                return (out, State::Normal);
            }
        }
        let mut state = state;
        let mut i = 0;
        let indent = line.len() - line.trim_start().len();
        if self.flavor == Flavor::Markdown {
            // list marks
            let t = &line[indent..];
            let mark = ["- [ ] ", "- [x] ", "- ", "* ", "+ "].iter().find(|m| t.starts_with(**m)).map(|m| m.len()).or_else(|| t.split_once(". ").filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map(|(n, _)| n.len() + 2));
            if let Some(n) = mark {
                push(0..indent, Kind::Text);
                push(indent..indent + n, Kind::Keyword);
                i = indent + n;
            }
        }
        while i < line.len() {
            let rest = &line[i..];
            let c = rest.chars().next().expect("not at the end");
            let n = c.len_utf8();
            match state {
                State::Block => {
                    let close = self.block.map_or("", |b| b.1);
                    match rest.find(close).filter(|_| !close.is_empty()) {
                        Some(k) => {
                            push(i..i + k + close.len(), Kind::Comment);
                            i += k + close.len();
                            state = State::Normal;
                        }
                        None => {
                            push(i..line.len(), Kind::Comment);
                            i = line.len();
                        }
                    }
                    continue;
                }
                State::Quoted { quote, triple } => {
                    let (end, closed) = string_end(rest, quote, triple, self.name != "TOML" || quote == '"');
                    push(i..i + end, Kind::String);
                    i += end;
                    if closed {
                        state = State::Normal;
                    }
                    continue;
                }
                _ => {}
            }
            if let Some((open, _)) = self.block {
                if rest.starts_with(open) {
                    push(i..i + open.len(), Kind::Comment);
                    i += open.len();
                    state = State::Block;
                    continue;
                }
            }
            if self.flavor == Flavor::Markdown {
                if c == '`' {
                    let k = rest[1..].find('`').map_or(rest.len(), |k| k + 2);
                    push(i..i + k, Kind::String);
                    i += k;
                } else if rest.starts_with("**") {
                    let k = rest[2..].find("**").map_or(2, |k| k + 4);
                    push(i..i + k, Kind::Function);
                    i += k;
                } else if c == '[' && rest.contains("](") {
                    let k = rest.find("](").and_then(|a| rest[a..].find(')').map(|b| a + b + 1)).unwrap_or(1);
                    push(i..i + k, Kind::Number);
                    i += k;
                } else {
                    push(i..i + n, Kind::Text);
                    i += n;
                }
                continue;
            }
            let comment = !self.line_comment.is_empty() && !matches!(self.flavor, Flavor::Markup) && self.name != "CSS" && rest.starts_with(self.line_comment)
                // in shells and config files `#` inside a word is not a comment
                && (self.line_comment != "#" || self.name == "Python" || i == 0 || line[..i].ends_with([' ', '\t', ';']));
            if comment {
                push(i..line.len(), Kind::Comment);
                break;
            }
            if self.flavor == Flavor::Markup {
                if c == '<' {
                    let name = rest[1..].find(|c: char| !(c.is_alphanumeric() || "/!?-:_".contains(c))).map_or(rest.len(), |k| k + 1);
                    push(i..i + name, Kind::Type);
                    i += name;
                } else if c == '>' || rest.starts_with("/>") {
                    let k = if c == '>' { 1 } else { 2 };
                    push(i..i + k, Kind::Type);
                    i += k;
                } else if self.quotes.contains(c) && line[..i].trim_end().ends_with('=') {
                    let (end, _) = string_end(&rest[n..], c, false, false);
                    push(i..i + n + end, Kind::String);
                    i += n + end;
                } else if c.is_alphabetic() {
                    let k = rest.find(|c: char| !(c.is_alphanumeric() || "-:_".contains(c))).unwrap_or(rest.len());
                    push(i..i + k, if rest[k..].starts_with('=') { Kind::Function } else { Kind::Text });
                    i += k;
                } else {
                    push(i..i + n, Kind::Text);
                    i += n;
                }
                continue;
            }
            if self.flavor == Flavor::Config && i == indent && c == '[' {
                push(i..line.len(), Kind::Type);
                break;
            }
            if self.flavor == Flavor::Config && i == indent {
                // the key before `=` or `:`
                let sep = if self.name == "YAML" { ':' } else { '=' };
                let body = rest.strip_prefix("- ").unwrap_or(rest);
                let skip = rest.len() - body.len();
                if let Some(k) = body.find(sep).filter(|&k| k > 0 && !body[..k].contains(['"', '\'', '#'])) {
                    push(i..i + skip, Kind::Punct);
                    push(i + skip..i + skip + k, Kind::Function);
                    push(i + skip + k..i + skip + k + 1, Kind::Punct);
                    i += skip + k + 1;
                    continue;
                }
            }
            if self.quotes.contains(c) {
                // Rust lifetimes are not character strings
                let triple = self.triple && rest.starts_with(&c.to_string().repeat(3));
                let open = if triple { 3 * n } else { n };
                let (end, closed) = string_end(&rest[open..], c, triple, true);
                push(i..i + open + end, if self.name == "JSON" && line[i + open + end..].trim_start().starts_with(':') { Kind::Function } else { Kind::String });
                i += open + end;
                if !closed && (triple || self.long_quotes.contains(c)) {
                    state = State::Quoted { quote: c, triple };
                }
                continue;
            }
            if self.name == "Rust" && c == '\'' {
                // 'x' or '\n' is a character; 'a is a lifetime
                let mut it = rest[1..].char_indices();
                let end = match it.next() {
                    Some((_, '\\')) => rest[2..].find('\'').map(|k| k + 3),
                    Some((_, x)) if rest[1 + x.len_utf8()..].starts_with('\'') => Some(2 + x.len_utf8()),
                    _ => None,
                };
                match end {
                    Some(k) => {
                        push(i..i + k, Kind::String);
                        i += k;
                    }
                    None => {
                        let k = rest[1..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(rest.len(), |k| k + 1);
                        push(i..i + k, Kind::Meta);
                        i += k;
                    }
                }
                continue;
            }
            if c.is_ascii_digit() {
                let k = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')).unwrap_or(rest.len());
                push(i..i + k, Kind::Number);
                i += k;
                continue;
            }
            if c.is_alphabetic() || c == '_' {
                let k = rest.find(|c: char| !(c.is_alphanumeric() || c == '_' || (c == '-' && self.name == "CSS"))).unwrap_or(rest.len());
                let word = &rest[..k];
                let after = &rest[k..];
                let kind = if self.keywords.split(' ').any(|w| w == word) {
                    Kind::Keyword
                } else if self.types.split(' ').any(|w| w == word) {
                    Kind::Type
                } else if self.name == "Rust" && after.starts_with('!') && !after.starts_with("!=") {
                    Kind::Meta
                } else if after.starts_with('(') {
                    Kind::Function
                } else if self.name == "CSS" && after.trim_start().starts_with(':') {
                    Kind::Function
                } else if matches!(self.name, "Rust" | "TypeScript" | "Go" | "Java / Kotlin / C#" | "C / C++") && word.chars().next().is_some_and(char::is_uppercase) && word.chars().any(char::is_lowercase) {
                    Kind::Type
                } else {
                    Kind::Text
                };
                push(i..i + k, kind);
                i += k;
                continue;
            }
            // attributes, decorators, preprocessor lines and shell variables
            if (c == '#' && self.name == "Rust" && (rest.starts_with("#[") || rest.starts_with("#!["))) || (c == '#' && self.name == "C / C++" && i == indent) {
                let k = if self.name == "Rust" { rest.find(']').map_or(rest.len(), |k| k + 1) } else { rest.find(char::is_whitespace).unwrap_or(rest.len()) };
                push(i..i + k, Kind::Meta);
                i += k;
                continue;
            }
            if (c == '@' && matches!(self.name, "Python" | "Java / Kotlin / C#" | "TypeScript")) || (c == '$' && self.name == "Shell") {
                let k = if rest.starts_with("${") { rest.find('}').map_or(rest.len(), |k| k + 1) } else { rest[1..].find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.' && self.name != "Shell")).map_or(rest.len(), |k| k + 1) };
                push(i..i + k, Kind::Meta);
                i += k;
                continue;
            }
            push(i..i + n, if c.is_whitespace() { Kind::Text } else { Kind::Punct });
            i += n;
        }
        (out, state)
    }
}

/// How far a string's text goes on this line (past the closing quote), and whether it closed.
fn string_end(s: &str, quote: char, triple: bool, escapes: bool) -> (usize, bool) {
    let close = if triple { quote.to_string().repeat(3) } else { quote.to_string() };
    let mut skip = false;
    for (i, c) in s.char_indices() {
        if skip {
            skip = false;
        } else if c == '\\' && escapes {
            skip = true;
        } else if s[i..].starts_with(&close) {
            return (i + close.len(), true);
        }
    }
    (s.len(), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn lang(file: &str) -> &'static Language {
        Language::of(Path::new(file), "")
    }
    fn kinds<'a>(l: &Language, line: &'a str, state: State) -> (Vec<(&'a str, Kind)>, State) {
        let (spans, s) = l.highlight(line, state);
        (spans.into_iter().filter(|(r, k)| *k != Kind::Text || !line[r.clone()].trim().is_empty()).map(|(r, k)| (&line[r], k)).collect(), s)
    }
    fn has(l: &Language, line: &str, piece: &str, kind: Kind) -> bool {
        kinds(l, line, State::Normal).0.contains(&(piece, kind))
    }

    #[test]
    fn languages_by_name_and_shebang() {
        assert_eq!(lang("a/main.rs").name, "Rust");
        assert_eq!(lang("Cargo.toml").name, "TOML");
        assert_eq!(lang("X.PY").name, "Python");
        assert_eq!(lang("README").name, "Markdown");
        assert_eq!(Language::of(Path::new("run"), "#!/usr/bin/env python3").name, "Python");
        assert_eq!(Language::of(Path::new("run"), "#!/bin/sh").name, "Shell");
        assert_eq!(lang("thing.zzz").name, "Plain Text");
        assert_eq!(lang("a.html").comment(), Some(("<!--".into(), "-->".into())));
        assert_eq!(lang("a.css").comment(), Some(("/*".into(), "*/".into())));
        assert_eq!(lang("a.sh").comment(), Some(("#".into(), String::new())));
    }

    #[test]
    fn rust_and_multi_line_constructs() {
        let r = lang("a.rs");
        let line = r#"pub fn go<'a>(x: &'a str) -> u32 { println!("hi {x}\""); 'y'; 42 } // done"#;
        for (p, k) in [("pub", Kind::Keyword), ("go", Kind::Text), ("'a", Kind::Meta), ("u32", Kind::Type), ("println!", Kind::Meta), (r#""hi {x}\"""#, Kind::String), ("'y'", Kind::String), ("42", Kind::Number), ("// done", Kind::Comment)] {
            if p == "go" {
                continue;
            }
            let found = kinds(r, line, State::Normal).0;
            assert!(found.iter().any(|f| f.0.starts_with(p.trim_end_matches('!')) && f.1 == k), "{p} {k:?} in {found:?}");
        }
        let (_, s) = kinds(r, "let a = 1; /* start", State::Normal);
        assert_eq!(s, State::Block);
        let (k, s) = kinds(r, "still */ let", s);
        assert_eq!((k[0].1, s), (Kind::Comment, State::Normal));
        assert!(k.contains(&("let", Kind::Keyword)));
        let py = lang("a.py");
        let (_, s) = kinds(py, "x = \"\"\"doc", State::Normal);
        assert_eq!(s, State::Quoted { quote: '"', triple: true });
        let (k, s) = kinds(py, "def inside\"\"\" if", s);
        assert_eq!((k[0], s), (("def inside\"\"\"", Kind::String), State::Normal));
        assert!(has(py, "@cache", "@cache", Kind::Meta));
    }

    #[test]
    fn config_markup_markdown_and_shell() {
        assert!(has(lang("a.toml"), "name = \"x\"  # n", "name ", Kind::Function));
        assert!(has(lang("a.toml"), "[package]", "[package]", Kind::Type));
        assert!(has(lang("a.yml"), "- key: value", "key", Kind::Function));
        assert!(has(lang("a.json"), "{\"a\": \"b\"}", "\"a\"", Kind::Function));
        assert!(has(lang("a.html"), "<a href=\"x\">t</a>", "\"x\"", Kind::String));
        assert!(has(lang("a.md"), "# Title", "# Title", Kind::Type));
        assert_eq!(lang("a.md").highlight("```rs", State::Normal).1, State::Fence);
        let sh = lang("a.sh");
        assert!(has(sh, "echo $HOME ${x} a#b # c", "# c", Kind::Comment) && has(sh, "echo $HOME", "$HOME", Kind::Meta));
    }

    /// Every language covers every line exactly, whatever the input.
    #[test]
    fn spans_always_cover_the_line() {
        let samples = ["", "x", "\"", "'", "\\", "/*", "*/", "<!--", "```", "é漢🙂 \"é\\", "#[a", "${", "<a b='", "= :", "- ", "1. x", "**b", "[a](", "'\\", "r\"'''"];
        for l in &LANGUAGES {
            let mut state = State::Normal;
            for _ in 0..3 {
                for a in samples {
                    for b in samples {
                        let line = format!("{a} {b}{a}");
                        let (spans, next) = l.highlight(&line, state);
                        let mut at = 0;
                        for (r, _) in spans {
                            assert_eq!(r.start, at, "{} {line:?}", l.name);
                            assert!(line.is_char_boundary(r.end), "{} {line:?}", l.name);
                            at = r.end;
                        }
                        assert_eq!(at, line.len(), "{} {line:?}", l.name);
                        state = next;
                    }
                }
            }
        }
    }
}
