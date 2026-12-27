//! Small things about text: times, widths, and a field to type in.

use std::time::{SystemTime, UNIX_EPOCH};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn step(seconds: i64) -> (i64, &'static str, &'static str) {
    let s = seconds.max(0);
    match s {
        0..60 => (0, "now", "just now"),
        60..3600 => (s / 60, "m", "minute"),
        3600..86400 => (s / 3600, "h", "hour"),
        86400..1209600 => (s / 86400, "d", "day"),
        1209600..5184000 => (s / 604800, "w", "week"),
        5184000..63072000 => (s / 2629800, "mo", "month"),
        _ => (s / 31557600, "y", "year"),
    }
}
/// "5m", "3d", "2y"
pub fn ago(time: i64) -> String {
    match step(now() - time) {
        (0, short, _) => short.into(),
        (n, short, _) => format!("{n}{short}"),
    }
}
/// "5 minutes ago"
pub fn ago_long(time: i64) -> String {
    match step(now() - time) {
        (0, _, long) => long.into(),
        (1, _, long) => format!("1 {long} ago"),
        (n, _, long) => format!("{n} {long}s ago"),
    }
}

pub fn width(s: &str) -> usize {
    s.width()
}

/// Cut to a width, with a mark where something is missing.
pub fn cut(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 1;
    for c in s.chars() {
        used += c.width().unwrap_or(0);
        if used > max {
            break;
        }
        out.push(c);
    }
    if max > 0 {
        out.push('…');
    }
    out
}

/// The end of a path matters more than its beginning.
pub fn cut_path(s: &str, max: usize) -> String {
    if s.width() <= max || max < 2 {
        return cut(s, max);
    }
    let mut tail: Vec<char> = vec![];
    let mut used = 1;
    for c in s.chars().rev() {
        used += c.width().unwrap_or(0);
        if used > max {
            break;
        }
        tail.push(c);
    }
    format!("…{}", tail.into_iter().rev().collect::<String>())
}

pub fn wrap(s: &str, max: usize) -> Vec<String> {
    let mut out = vec![];
    for line in s.lines() {
        let mut now = String::new();
        for word in line.split(' ') {
            if !now.is_empty() && now.width() + 1 + word.width() > max {
                out.push(std::mem::take(&mut now));
            } else if !now.is_empty() {
                now.push(' ');
            }
            now.push_str(word);
            while now.width() > max.max(1) {
                let mut head = String::new();
                while let Some(c) = now.chars().next() {
                    if head.width() + c.width().unwrap_or(0) > max.max(1) {
                        break;
                    }
                    head.push(c);
                    now.remove(0);
                }
                if head.is_empty() {
                    break;
                }
                out.push(head);
            }
        }
        out.push(now);
    }
    out
}

pub fn initials(name: &str) -> String {
    let mut words = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let first = words.next().and_then(|w| w.chars().next());
    let last = words.next_back().and_then(|w| w.chars().next()).or_else(|| name.chars().filter(|c| c.is_alphanumeric()).nth(1));
    let s: String = [first, last].into_iter().flatten().flat_map(|c| c.to_uppercase()).collect();
    if s.width() == 2 { s } else { format!("{:<2}", cut(&s, 2)) }
}

/// The same number for the same name, always.
pub fn number_of(name: &str) -> usize {
    let h = name.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    ((h ^ (h >> 29) ^ (h >> 47)) & 0xffff) as usize
}

/// Days since 1970 of a date, and back again. (Howard Hinnant's method)
pub fn day_number(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
pub fn month_of(day: i64) -> (i64, i64) {
    let z = day + 719468;
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    (if mp < 10 { mp + 3 } else { mp - 9 }, doy - (153 * mp + 2) / 5 + 1)
}

/// Letters of `want` in this order inside `have`: smaller is better, None is no match.
pub fn fuzzy(want: &str, have: &str) -> Option<usize> {
    let have = have.to_lowercase();
    let want = want.to_lowercase();
    if want.is_empty() {
        return Some(0);
    }
    if let Some(at) = have.find(&want) {
        return Some(at);
    }
    let mut at = 0;
    let mut gaps = 1000;
    for c in want.chars().filter(|c| !c.is_whitespace()) {
        let next = have[at..].find(c)?;
        gaps += next;
        at += next + c.len_utf8();
    }
    Some(gaps)
}

/// A field to type in, with one or more lines.
#[derive(Clone, Default)]
pub struct Area {
    pub lines: Vec<String>,
    pub row: usize,
    /// In characters, not bytes.
    pub col: usize,
}

impl Area {
    pub fn new(text: &str) -> Area {
        let mut lines: Vec<String> = text.trim_end().split('\n').map(|l| l.replace('\t', "    ").replace('\r', "")).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        let row = lines.len() - 1;
        Area { col: lines[row].chars().count(), row, lines }
    }
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|l| l.trim().is_empty())
    }
    fn line(&mut self) -> &mut String {
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        &mut self.lines[self.row]
    }
    fn byte(&self, col: usize) -> usize {
        let l = self.lines.get(self.row).map(String::as_str).unwrap_or("");
        l.char_indices().nth(col).map(|(i, _)| i).unwrap_or(l.len())
    }
    fn len(&self) -> usize {
        self.lines.get(self.row).map(|l| l.chars().count()).unwrap_or(0)
    }
    pub fn insert(&mut self, text: &str) {
        for (i, part) in text.replace("\r\n", "\n").replace('\r', "\n").split('\n').enumerate() {
            if i > 0 {
                self.newline();
            }
            let part: String = part.replace('\t', "    ").chars().filter(|c| !c.is_control()).collect();
            let at = self.byte(self.col);
            self.line().insert_str(at, &part);
            self.col += part.chars().count();
        }
    }
    pub fn newline(&mut self) {
        let at = self.byte(self.col);
        let rest = self.line().split_off(at);
        self.lines.insert(self.row + 1, rest);
        self.row += 1;
        self.col = 0;
    }
    fn word_left(&self) -> usize {
        let chars: Vec<char> = self.lines.get(self.row).map(|l| l.chars().collect()).unwrap_or_default();
        let mut i = self.col.min(chars.len());
        while i > 0 && !chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        while i > 0 && chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        i
    }
    fn word_right(&self) -> usize {
        let chars: Vec<char> = self.lines.get(self.row).map(|l| l.chars().collect()).unwrap_or_default();
        let mut i = self.col;
        while i < chars.len() && !chars[i].is_alphanumeric() {
            i += 1;
        }
        while i < chars.len() && chars[i].is_alphanumeric() {
            i += 1;
        }
        i
    }
    fn delete(&mut self, from: usize, to: usize) {
        let (a, b) = (self.byte(from), self.byte(to));
        self.line().replace_range(a..b, "");
        self.col = from;
    }
    /// True if the key was for typing.
    pub fn key(&mut self, key: &str) -> bool {
        self.line();
        match key {
            "left" if self.col > 0 => self.col -= 1,
            "left" if self.row > 0 => {
                self.row -= 1;
                self.col = self.len();
            }
            "right" if self.col < self.len() => self.col += 1,
            "right" if self.row + 1 < self.lines.len() => {
                self.row += 1;
                self.col = 0;
            }
            "up" if self.row > 0 => {
                self.row -= 1;
                self.col = self.col.min(self.len());
            }
            "down" if self.row + 1 < self.lines.len() => {
                self.row += 1;
                self.col = self.col.min(self.len());
            }
            "home" | "ctrl+a" => self.col = 0,
            "end" | "ctrl+e" => self.col = self.len(),
            "alt+left" | "alt+b" | "ctrl+left" => self.col = self.word_left(),
            "alt+right" | "alt+f" | "ctrl+right" => self.col = self.word_right(),
            "backspace" if self.col > 0 => self.delete(self.col - 1, self.col),
            "backspace" if self.row > 0 => {
                let rest = self.lines.remove(self.row);
                self.row -= 1;
                self.col = self.len();
                self.line().push_str(&rest);
            }
            "delete" if self.col < self.len() => self.delete(self.col, self.col + 1),
            "ctrl+w" | "alt+backspace" => self.delete(self.word_left(), self.col),
            "ctrl+u" => self.delete(0, self.col),
            "ctrl+k" => self.delete(self.col, self.len()),
            "left" | "right" | "up" | "down" | "backspace" | "delete" => {}
            "space" => self.insert(" "),
            k if k.chars().count() == 1 => self.insert(k),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing() {
        let mut a = Area::new("");
        a.insert("héllo wörld");
        a.key("alt+left");
        a.key("x");
        assert_eq!(a.text(), "héllo xwörld");
        a.newline();
        a.insert("two\nthree");
        assert_eq!((a.lines.len(), a.row), (3, 2));
        a.key("ctrl+u");
        a.key("backspace");
        assert_eq!(a.text(), "héllo x\ntwowörld");
        a.key("ctrl+w");
        a.key("end");
        a.key("delete");
        assert_eq!(a.text(), "héllo x\nwörld");
    }

    #[test]
    fn dates() {
        assert_eq!(day_number(1970, 1, 1), 0);
        assert_eq!(day_number(2024, 2, 29), 19782);
        for d in (0..40000).step_by(17) {
            let (m, day) = month_of(d);
            assert!((1..=12).contains(&m) && (1..=31).contains(&day));
        }
        assert_eq!(month_of(19782), (2, 29));
        assert_eq!((ago(now() - 7200), ago_long(now() - 90000)), ("2h".into(), "1 day ago".into()));
    }

    #[test]
    fn cutting() {
        assert_eq!(cut("hello", 4), "hel…");
        assert_eq!(cut_path("src/very/long.rs", 8), "…long.rs");
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!((initials("Ada Lovelace"), initials("torvalds"), initials("x")), ("AL".into(), "TO".into(), "X ".into()));
        assert!(fuzzy("fxl", "fix/login").is_some() && fuzzy("zz", "fix").is_none());
    }
}
