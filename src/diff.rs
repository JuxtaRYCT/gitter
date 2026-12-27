//! A text diff as lines to show, pieces of it as patches to stage, and colors for the code.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    File,
    Meta,
    Hunk,
    Same,
    Add,
    Del,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub kind: Kind,
    /// Without the sign in front.
    pub text: String,
    pub old: u32,
    pub new: u32,
    /// The part that differs from its partner line, in bytes.
    pub changed: Option<(usize, usize)>,
    pub hunk: usize,
    /// "\ No newline at end of file" follows.
    pub open_end: bool,
}

#[derive(Clone, Default)]
pub struct Diff {
    pub lines: Vec<Line>,
    /// For each hunk its line, and the header of the file it belongs to.
    pub hunks: Vec<(usize, usize)>,
    pub headers: Vec<String>,
    pub binary: bool,
}

/// More than this is not something anybody reads, and would make scrolling slow.
const MOST: usize = 60_000;

pub fn parse(text: &str) -> Diff {
    let mut d = Diff::default();
    let (mut old, mut new, mut inside) = (0, 0, false);
    let push = |d: &mut Diff, kind, text: &str, old, new| {
        let hunk = d.hunks.len().saturating_sub(1);
        d.lines.push(Line { kind, text: text.replace('\t', "    ").replace('\r', ""), old, new, changed: None, hunk, open_end: false });
    };
    for line in text.split('\n').take(MOST) {
        if line.starts_with("diff --git ") || line.starts_with("diff --cc ") {
            inside = false;
            d.headers.push(format!("{line}\n"));
            continue;
        }
        if line.starts_with("@@") {
            let mut numbers = line.split(' ').filter_map(|p| p.strip_prefix(['-', '+'])).map(|p| p.split(',').next().and_then(|n| n.parse().ok()).unwrap_or(0));
            old = numbers.next().unwrap_or(0);
            new = numbers.last().unwrap_or(0);
            inside = true;
            let header = d.headers.len().saturating_sub(1);
            d.hunks.push((d.lines.len(), header));
            let place = line.trim_start_matches('@').split_once("@@").map(|(_, p)| p.trim_start_matches('@').trim()).unwrap_or("");
            push(&mut d, Kind::Hunk, place, old, new);
            continue;
        }
        if !inside {
            if let Some(h) = d.headers.last_mut() {
                h.push_str(line);
                h.push('\n');
            }
            if let Some(path) = line.strip_prefix("+++ ") {
                let path = path.trim_end_matches('\t');
                let before = d.headers.last().and_then(|h| h.lines().find_map(|l| l.strip_prefix("--- "))).unwrap_or("").trim_end_matches('\t').to_string();
                let name = if path == "/dev/null" { before.strip_prefix("a/").unwrap_or(&before) } else { path.strip_prefix("b/").unwrap_or(path) }.to_string();
                push(&mut d, Kind::File, &name, 0, 0);
            } else if line.starts_with("Binary files") || line.starts_with("GIT binary") {
                d.binary = true;
                push(&mut d, Kind::Meta, "A file that is not text", 0, 0);
            } else if line.starts_with("rename from") || line.starts_with("new file") || line.starts_with("deleted file") || line.starts_with("old mode") || line.starts_with("new mode") {
                push(&mut d, Kind::Meta, line, 0, 0);
            }
            continue;
        }
        match line.chars().next() {
            Some('+') => {
                push(&mut d, Kind::Add, &line[1..], 0, new);
                new += 1;
            }
            Some('-') => {
                push(&mut d, Kind::Del, &line[1..], old, 0);
                old += 1;
            }
            Some(' ') => {
                push(&mut d, Kind::Same, &line[1..], old, new);
                old += 1;
                new += 1;
            }
            Some('\\') => {
                if let Some(l) = d.lines.last_mut() {
                    l.open_end = true;
                }
            }
            _ => {}
        }
    }
    mark_changes(&mut d.lines);
    d
}

/// Where as many lines came as went, marks what is different inside each pair.
fn mark_changes(lines: &mut [Line]) {
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != Kind::Del {
            i += 1;
            continue;
        }
        let dels = lines[i..].iter().take_while(|l| l.kind == Kind::Del).count();
        let adds = lines[i + dels..].iter().take_while(|l| l.kind == Kind::Add).count();
        if dels == adds {
            for k in 0..dels {
                let (a, b) = (&lines[i + k].text, &lines[i + dels + k].text);
                let front: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
                let back: usize = a[front..].chars().rev().zip(b[front..].chars().rev()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
                let (from_a, to_a, from_b, to_b) = (front, a.len() - back, front, b.len() - back);
                // Two lines with nothing in common are not a change of one another
                if front + back > a.trim().len().min(b.trim().len()) / 3 {
                    lines[i + k].changed = Some((from_a, to_a));
                    lines[i + dels + k].changed = Some((from_b, to_b));
                }
            }
        }
        i += dels + adds;
    }
}

/// A patch with only the lines that `wanted` picks. For `reverse` (unstage, discard) the
/// patch is applied backwards, so the lines that are left out have to stay as they are now.
/// Works on the text from git, because the lines to show have lost their tabs.
pub fn patch(text: &str, reverse: bool, wanted: impl Fn(usize) -> bool) -> Option<String> {
    let mut out = String::new();
    let mut header = String::new();
    let mut body = String::new();
    let mut hunk = String::new();
    let (mut inside, mut index, mut any, mut kept) = (false, 0usize, false, true);
    let mut in_hunk = false;
    let flush = |body: &mut String, hunk: &mut String, any: &mut bool| {
        if *any {
            body.push_str(hunk);
        }
        hunk.clear();
        *any = false;
    };
    for line in text.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            flush(&mut body, &mut hunk, &mut any);
            if !body.is_empty() {
                out.push_str(&header);
                out.push_str(&body);
            }
            header.clear();
            body.clear();
            inside = true;
            in_hunk = false;
        }
        if line.starts_with("@@") {
            flush(&mut body, &mut hunk, &mut any);
            in_hunk = true;
            index += 1; // parse() makes a line of it too
            hunk.push_str(line);
            continue;
        }
        if !in_hunk {
            if inside {
                header.push_str(line);
                if line.starts_with("+++ ") || line.starts_with("rename from") || line.starts_with("new file") || line.starts_with("deleted file") || line.starts_with("old mode") || line.starts_with("new mode") || line.starts_with("Binary files") {
                    index += 1;
                }
            }
            continue;
        }
        match line.as_bytes()[0] {
            sign @ (b'+' | b'-') => {
                let pick = wanted(index);
                index += 1;
                kept = true;
                if pick {
                    hunk.push_str(line);
                    any = true;
                } else if (sign == b'-') != reverse {
                    hunk.push(' ');
                    hunk.push_str(&line[1..]);
                } else {
                    kept = false;
                }
            }
            b' ' => {
                index += 1;
                kept = true;
                hunk.push_str(line);
            }
            b'\\' if kept => hunk.push_str(line),
            _ => {}
        }
    }
    flush(&mut body, &mut hunk, &mut any);
    if !body.is_empty() {
        out.push_str(&header);
        out.push_str(&body);
    }
    (!out.is_empty()).then_some(out)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Plain,
    Word,
    Text,
    Number,
    Note,
    Name,
    Mark,
}

const WORDS: &[&str] = &[
    "abstract", "and", "as", "async", "await", "begin", "bool", "boolean", "break", "case", "catch", "char", "class", "const", "continue", "crate", "def", "default", "defer", "del", "delete", "do", "double", "elif", "else", "elseif", "end", "enum", "esac", "except", "export", "extends", "extern", "false", "False", "fi", "final",
    "finally", "float", "fn", "for", "foreach", "from", "func", "fun", "function", "global", "go", "if", "impl", "implements", "import", "in", "include", "instanceof", "int", "interface", "is", "lambda", "let", "local", "loop", "map", "match", "mod", "module", "move", "mut", "namespace", "new", "nil", "None", "nonlocal", "not", "null",
    "object", "of", "or", "override", "package", "pass", "private", "protected", "pub", "public", "raise", "range", "readonly", "ref", "repeat", "require", "return", "satisfies", "select", "self", "Self", "static", "string", "struct", "super", "switch", "template", "then", "this", "throw", "trait", "true", "True", "try", "type", "typedef",
    "typeof", "undefined", "union", "unless", "unsafe", "until", "use", "using", "val", "var", "void", "when", "where", "while", "with", "yield",
];

/// Rough colors for code in any language: words, text, numbers, notes. One line at a time.
pub fn tones(path: &str, line: &str) -> Vec<(usize, usize, Tone)> {
    let ext = path.rsplit('.').next().unwrap_or("");
    if matches!(ext, "md" | "txt" | "lock" | "csv" | "svg") {
        return vec![(0, line.len(), Tone::Plain)];
    }
    let note = match ext {
        "py" | "sh" | "bash" | "zsh" | "rb" | "toml" | "yml" | "yaml" | "conf" | "pl" | "r" | "ex" | "exs" | "nix" | "tf" | "cmake" | "fish" => "#",
        "lua" | "sql" | "hs" | "elm" => "--",
        "vim" => "\"",
        "json" => "\0",
        _ => "//",
    };
    let bytes = line.as_bytes();
    let trimmed = line.trim_start();
    if note == "//" && (trimmed.starts_with("* ") || trimmed.starts_with("/*") || trimmed == "*/" || trimmed == "*") {
        return vec![(0, line.len(), Tone::Note)];
    }
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let from = i;
        let c = bytes[i];
        let tone = if line.is_char_boundary(i) && line[i..].starts_with(note) && (note != "#" || i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            i = bytes.len();
            Tone::Note
        } else if matches!(c, b'"' | b'\'' | b'`') {
            // An apostrophe in the middle of a word is no text, and neither is a lifetime in Rust
            let end = (i + 1..bytes.len()).find(|&k| bytes[k] == c && bytes[k - 1] != b'\\');
            match end {
                Some(end) if !(c == b'\'' && i > 0 && bytes[i - 1].is_ascii_alphanumeric()) => {
                    i = end + 1;
                    Tone::Text
                }
                _ => {
                    i += 1;
                    Tone::Plain
                }
            }
        } else if c.is_ascii_digit() {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_') {
                i += 1;
            }
            Tone::Number
        } else if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] >= 0x80) {
                i += 1;
            }
            let word = &line[from..i];
            if WORDS.contains(&word) {
                Tone::Word
            } else if bytes.get(i) == Some(&b'(') {
                Tone::Name
            } else {
                Tone::Plain
            }
        } else {
            i += 1;
            if c.is_ascii_whitespace() { Tone::Plain } else { Tone::Mark }
        };
        match out.last_mut() {
            Some((_, end, t)) if *t == tone => *end = i,
            _ => out.push((from, i, tone)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,4 +1,5 @@ fn main\n one\n-two\n-three\n+2\n+3\n+new\n four\n";

    #[test]
    fn lines_and_numbers() {
        let d = parse(TEXT);
        assert_eq!(d.lines.iter().map(|l| l.kind).collect::<Vec<_>>(), [Kind::File, Kind::Hunk, Kind::Same, Kind::Del, Kind::Del, Kind::Add, Kind::Add, Kind::Add, Kind::Same]);
        assert_eq!((d.lines[8].old, d.lines[8].new), (4, 5));
        assert_eq!(d.lines[1].text, "fn main");
    }

    #[test]
    fn a_patch_of_some_lines() {
        let d = parse(TEXT);
        // Pick "-two" and "+2", by their place in the lines shown
        let pick = |i: usize| d.lines[i].text == "two" || d.lines[i].text == "2";
        assert_eq!(patch(TEXT, false, pick).unwrap(), "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,4 +1,5 @@ fn main\n one\n-two\n three\n+2\n four\n");
        assert_eq!(patch(TEXT, true, pick).unwrap(), "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,4 +1,5 @@ fn main\n one\n-two\n+2\n 3\n new\n four\n");
        assert_eq!(patch(TEXT, false, |_| false), None);
    }

    #[test]
    fn what_changed_inside() {
        let d = parse("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-let a = 1;\n+let abc = 1;\n");
        assert_eq!(d.lines[2].changed, Some((5, 5)));
        assert_eq!(d.lines[3].changed, Some((5, 7)));
    }

    #[test]
    fn colors() {
        let t = tones("a.rs", "let x = \"a // b\"; // note é");
        assert_eq!(t[0].2, Tone::Word);
        assert!(t.iter().any(|&(a, b, t)| t == Tone::Text && b - a == 8));
        assert_eq!(t.last().unwrap().2, Tone::Note);
        for path in ["a.py", "a.lua", "a.json", "a"] {
            tones(path, "été 'x\" # don't -- 1.5e3 \u{1F600}"); // any bytes, no panic
        }
    }
}
