//! Drawing. Nothing here changes the repository; it fills the screen and remembers what is
//! where, so that the mouse finds it.

use crate::app::*;
use crate::diff::{Kind, Tone, tones};
use crate::git::*;
use crate::history::Scope;
use crate::keys::{Cmd, KEYS};
use crate::text::*;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use std::collections::HashMap;

type Hits = Vec<(Rect, Hit)>;

fn fg(c: Color) -> Style {
    Style::new().fg(c)
}
/// Writes until `end`, and gives back where the next text goes.
fn put(b: &mut Buffer, x: u16, y: u16, end: u16, text: &str, style: Style) -> u16 {
    let area = b.area;
    let end = end.min(area.right());
    if x >= end || y >= area.bottom() || y < area.y {
        return x;
    }
    let left = (end - x) as usize;
    let text = if width(text) > left { cut(text, left) } else { text.to_string() };
    b.set_stringn(x, y, &text, left, style).0
}
fn put_right(b: &mut Buffer, from: u16, y: u16, end: u16, text: &str, style: Style) -> u16 {
    let w = width(text) as u16;
    let x = end.saturating_sub(w).max(from);
    put(b, x, y, end, text, style);
    x
}
fn fill(b: &mut Buffer, r: Rect, color: Color) {
    b.set_style(r.intersection(b.area), Style::new().bg(color));
}
fn wipe(b: &mut Buffer, r: Rect) {
    let r = r.intersection(b.area);
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            b[(x, y)].reset();
        }
    }
}
fn line_down(b: &mut Buffer, x: u16, r: Rect, color: Color) {
    for y in r.y..r.bottom() {
        put(b, x, y, x + 1, "│", fg(color));
    }
}

struct Pen<'a> {
    b: &'a mut Buffer,
    a: &'a App,
    hits: Hits,
}
impl Pen<'_> {
    fn over(&self, r: Rect) -> bool {
        self.a.popups.is_empty() && self.a.set.mouse && r.contains(self.a.mouse.into())
    }
    /// Rounded, filled text.
    fn pill(&mut self, x: u16, y: u16, end: u16, text: &str, ink: Color, color: Color) -> u16 {
        if x + 3 > end {
            return x;
        }
        let i = &self.a.icons;
        let x = put(self.b, x, y, end, i.left, fg(color));
        let x = put(self.b, x, y, end.saturating_sub(1), text, fg(ink).bg(color).add_modifier(Modifier::BOLD));
        put(self.b, x, y, end, i.right, fg(color))
    }
    fn button(&mut self, x: u16, y: u16, end: u16, text: &str, hit: Hit) -> u16 {
        let r = Rect::new(x, y, width(text) as u16 + 2, 1);
        if r.right() > end {
            return x;
        }
        let t = &self.a.theme;
        let (ink, back) = if self.over(r) { (t.ink, t.accent) } else { (t.accent, t.raised) };
        self.pill(x, y, end, text, ink, back);
        self.hits.push((r, hit));
        r.right()
    }
    fn row(&mut self, r: Rect, selected: bool, focused: bool) {
        let t = &self.a.theme;
        if selected {
            fill(self.b, r, if focused { t.select } else { t.raised });
            if t.select == Color::Black {
                self.b.set_style(r, Style::new().add_modifier(if focused { Modifier::REVERSED } else { Modifier::BOLD }));
            }
        } else if self.over(r) {
            fill(self.b, r, t.over);
        }
    }
}

pub fn draw(a: &mut App, f: &mut Frame) {
    let all = f.area();
    a.narrow = all.width < 72;
    if all.width < 10 || all.height < 4 {
        return;
    }
    let body = Rect::new(all.x, all.y + 1, all.width, all.height - if all.height > 8 { 2 } else { 1 });
    let parts = split(a, body);
    measure(a, &parts);
    a.cursor = None;
    let mut cursor = None;
    let mut p = Pen { b: f.buffer_mut(), a, hits: vec![] };
    header(&mut p, Rect::new(all.x, all.y, all.width, 1));
    if all.height > 8 {
        footer(&mut p, Rect::new(all.x, all.bottom() - 1, all.width, 1));
    }
    let edge = p.a.theme.edge;
    for (i, (part, r)) in parts.iter().enumerate() {
        let r = *r;
        if i > 0 && r.x > body.x {
            line_down(p.b, r.x - 1, r, edge);
        }
        match part {
            Part::Side => side(&mut p, r, &mut cursor),
            Part::Graph => graph(&mut p, r),
            Part::Diff => {
                if let Cover::Diff(d) = &p.a.cover {
                    diff(&mut p, r, d, false);
                }
            }
            Part::Blame => blame(&mut p, r),
            Part::Detail => detail(&mut p, r),
            Part::Files => files(&mut p, r),
            Part::Message => message(&mut p, r, &mut cursor),
            Part::Work => work(&mut p, r),
            Part::Table => table(&mut p, r, &mut cursor),
            Part::Pulse => pulse(&mut p, r),
        }
    }
    for i in 0..p.a.popups.len() {
        popup(&mut p, all, i, &mut cursor);
    }
    let hits = std::mem::take(&mut p.hits);
    a.hits = hits;
    if let Some(c) = cursor {
        f.set_cursor_position(c);
        a.cursor = Some(c);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Side,
    Graph,
    Diff,
    Blame,
    Detail,
    Files,
    Message,
    Work,
    Table,
    Pulse,
}

fn split(a: &App, r: Rect) -> Vec<(Part, Rect)> {
    let cover = match a.cover {
        Cover::None => Part::Graph,
        Cover::Diff(_) => Part::Diff,
        Cover::Blame(_) => Part::Blame,
    };
    match a.view {
        View::Branches => vec![(Part::Table, r)],
        View::Pulse => vec![(Part::Pulse, r)],
        View::Graph => {
            if a.narrow || a.alone {
                let only = match a.focus {
                    Focus::Side => Part::Side,
                    Focus::Detail => Part::Detail,
                    _ => cover,
                };
                return vec![(only, r)];
            }
            let side = (r.width / 5).clamp(24, 38);
            let rest = Rect::new(r.x + side + 1, r.y, r.width - side - 1, r.height);
            let mut out = vec![(Part::Side, Rect::new(r.x, r.y, side, r.height))];
            if r.width >= 130 {
                let w = (r.width * 3 / 10).clamp(38, 74);
                out.push((cover, Rect::new(rest.x, r.y, rest.width - w - 1, r.height)));
                out.push((Part::Detail, Rect::new(rest.right() - w, r.y, w, r.height)));
            } else if r.height >= 24 {
                let h = r.height * 2 / 5;
                out.push((cover, Rect::new(rest.x, r.y, rest.width, r.height - h)));
                out.push((Part::Detail, Rect::new(rest.x, r.bottom() - h, rest.width, h)));
            } else {
                out.push((if a.focus == Focus::Detail { Part::Detail } else { cover }, rest));
            }
            out
        }
        View::Changes => {
            let lines = (a.message.lines.len() as u16).clamp(3, (r.height / 3).max(3)) + 3;
            let w = if a.narrow { r.width } else { (r.width / 3).clamp(36, 56) };
            if (a.narrow || a.alone) && a.focus == Focus::Main {
                return vec![(Part::Work, r)];
            }
            let mut out = vec![(Part::Files, Rect::new(r.x, r.y, w, r.height.saturating_sub(lines))), (Part::Message, Rect::new(r.x, r.bottom().saturating_sub(lines), w, lines.min(r.height)))];
            if !a.narrow {
                out.push((Part::Work, Rect::new(r.x + w + 1, r.y, r.width - w - 1, r.height)));
            }
            out
        }
    }
}

/// The lists have to know how many rows they have.
fn measure(a: &mut App, parts: &[(Part, Rect)]) {
    let (rows, table_len) = (a.rows(), a.table_rows().len());
    let set = |l: &mut List, high: u16, len: usize| {
        if l.high != high as usize {
            l.high = high as usize;
            l.follow(len);
        }
        l.top = l.top.min(len.saturating_sub(1));
    };
    for (part, r) in parts {
        match part {
            Part::Side => {
                let len = a.side_rows.len();
                set(&mut a.side, r.height - u16::from(a.filter.is_some()), len);
            }
            Part::Graph => set(&mut a.main, r.height - u16::from(a.scope != Scope::All), rows),
            Part::Diff => {
                if let Cover::Diff(d) = &mut a.cover {
                    let len = d.diff.lines.len();
                    set(&mut d.list, r.height - 1, len);
                }
            }
            Part::Blame => {
                if let Cover::Blame(b) = &mut a.cover {
                    let len = b.blame.lines.len();
                    set(&mut b.list, r.height - 1, len);
                }
            }
            Part::Work => {
                if let Some(d) = &mut a.diff {
                    let len = d.diff.lines.len();
                    set(&mut d.list, r.height - 1, len);
                }
            }
            Part::Table => set(&mut a.table, r.height.saturating_sub(2), table_len),
            _ => {}
        }
    }
    a.pick_file();
}

const SPIN: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

fn header(p: &mut Pen, r: Rect) {
    let a = p.a;
    let t = &a.theme;
    let y = r.y;
    let mut x = r.x;
    let small = r.width < 72;
    if !small && a.embed.is_none() {
        let name = a.repo.root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        x = p.pill(x, y, r.right(), &cut(&name, 24), t.ink, t.accent) + 1;
    }
    let branch = if !a.refs.branch.is_empty() { a.refs.branch.clone() } else if a.refs.head.len() > 7 { format!("at {}", &a.refs.head[..7]) } else { "…".into() };
    x = put(p.b, x, y, r.right(), &format!("{} ", a.icons.branch), fg(t.accent));
    x = put(p.b, x, y, r.right(), &cut(&branch, if small { 18 } else { 32 }), fg(t.text).add_modifier(Modifier::BOLD)) + 1;
    if let Some(b) = a.refs.local.iter().find(|b| b.head) {
        if b.ahead > 0 {
            x = put(p.b, x, y, r.right(), &format!("↑{} ", b.ahead), fg(t.green));
        }
        if b.behind > 0 {
            x = put(p.b, x, y, r.right(), &format!("↓{} ", b.behind), fg(t.yellow));
        }
    }
    if let Some(doing) = &a.refs.doing {
        x = p.pill(x, y, r.right(), doing, t.ink, t.yellow) + 1;
        if !small {
            x = p.button(x, y, r.right(), "go on", Hit::Do(Cmd::Continue)) + 1;
            x = p.button(x, y, r.right(), "give up", Hit::Do(Cmd::Abort)) + 1;
        }
    }
    let mut end = r.right();
    // On the right: what is going on, and the three things you do most with a server
    for (text, cmd) in [("push", Cmd::Push), ("pull", Cmd::Pull), ("fetch", Cmd::Fetch)] {
        let w = text.len() as u16 + 2;
        if end > x + w + 2 {
            end -= w;
            p.button(end, y, end + w, text, Hit::Do(cmd));
            end -= 1;
        }
    }
    if let Some(busy) = a.busy.first() {
        let spin = SPIN[(a.began.elapsed().as_millis() / 80) as usize % SPIN.len()];
        end = put_right(p.b, x, y, end, &format!("{spin} {} ", cut(busy, 40)), fg(t.accent));
    } else if !small {
        end = put_right(p.b, (x + 46).min(end), y, end, &format!("{} ", a.checked()), fg(t.faint));
    }
    if small && a.embed.as_deref() == Some("changes") {
        return;
    }
    x += 1;
    let count = a.status.total();
    let tabs = [(View::Graph, "Graph", 0), (View::Changes, "Changes", count), (View::Branches, "Branches", 0), (View::Pulse, "Pulse", 0)];
    for (view, title, n) in tabs {
        let title = if small { title[..1].to_string() } else { title.to_string() };
        let text = if n > 0 { format!("{title} {n}") } else { title };
        let r = Rect::new(x, y, width(&text) as u16 + 2, 1);
        if r.right() >= end {
            break;
        }
        if a.view == view {
            p.pill(x, y, end, &text, t.accent, t.raised);
        } else {
            let color = if p.over(r) { t.text } else { t.dim };
            put(p.b, x + 1, y, end, &text, fg(color));
        }
        p.hits.push((r, Hit::View(view)));
        x = r.right() + 1;
    }
}

fn footer(p: &mut Pen, r: Rect) {
    let a = p.a;
    let t = &a.theme;
    let y = r.y;
    let mut x = r.x + 1;
    if let Some((text, good, _)) = &a.toast {
        x = put(p.b, x, y, r.right(), &format!("{} {text}  ", if *good { "" } else { a.icons.warn }), fg(if *good { t.green } else { t.yellow }));
    }
    let ctx = a.ctx();
    if a.view == View::Changes && a.focus == Focus::Text {
        let hints = [("enter", "commit"), ("alt+enter", "new line"), ("ctrl+j", "commit from any line"), ("esc", "back")];
        for (k, h) in hints {
            x = put(p.b, x, y, r.right(), k, fg(t.accent)) + 1;
            x = put(p.b, x, y, r.right(), h, fg(t.dim)) + 2;
        }
        return;
    }
    let here = KEYS.iter().filter(|e| !e.hint.is_empty() && ctx.is_some_and(|c| e.ctx.contains(&c)));
    let every = KEYS.iter().filter(|e| !e.hint.is_empty() && e.ctx.is_empty() && !matches!(e.cmd, Cmd::Fetch | Cmd::Pull | Cmd::Push));
    let help = Rect::new(r.right().saturating_sub(7), y, 7, 1);
    for e in here.chain(every) {
        let w = (width(e.key) + 1 + width(e.hint)) as u16;
        if x + w + 1 > help.x {
            break;
        }
        let at = Rect::new(x, y, w, 1);
        let on = p.over(at);
        x = put(p.b, x, y, r.right(), e.key, fg(t.accent)) + 1;
        x = put(p.b, x, y, r.right(), e.hint, fg(if on { t.text } else { t.dim })) + 2;
        p.hits.push((at, Hit::Do(e.cmd)));
    }
    if x < help.x {
        put(p.b, help.x, y, r.right(), "?", fg(t.accent));
        put(p.b, help.x + 2, y, r.right(), "help", fg(if p.over(help) { t.text } else { t.dim }));
        p.hits.push((help, Hit::Do(Cmd::Help)));
    }
}

fn field(p: &mut Pen, x: u16, y: u16, end: u16, icon: &str, area: &Area, hint: &str, live: bool, cursor: &mut Option<(u16, u16)>) {
    let t = &p.a.theme;
    let x = put(p.b, x, y, end, &format!("{icon} "), fg(t.accent));
    let line = area.lines.get(area.row).cloned().unwrap_or_default();
    if line.is_empty() && !live {
        put(p.b, x, y, end, hint, fg(t.faint));
    }
    typed(p.b, x, y, end, &line, area.col, fg(t.text), live, cursor);
}
/// One line of a text field, moved so that the cursor can be seen.
fn typed(b: &mut Buffer, x: u16, y: u16, end: u16, line: &str, col: usize, style: Style, live: bool, cursor: &mut Option<(u16, u16)>) {
    let room = end.saturating_sub(x).max(2) as usize;
    let before: String = line.chars().take(col).collect();
    let mut skip = 0;
    while width(&before.chars().skip(skip).collect::<String>()) + 1 > room {
        skip += 1;
    }
    let shown: String = line.chars().skip(skip).collect();
    b.set_stringn(x, y, &shown, room, style);
    if live {
        *cursor = Some((x + width(&before.chars().skip(skip).collect::<String>()) as u16, y));
    }
}

// ---- Branches on the left ----
fn side(p: &mut Pen, r: Rect, cursor: &mut Option<(u16, u16)>) {
    let a = p.a;
    let t = &a.theme;
    p.hits.push((r, Hit::Focus(Focus::Side)));
    let mut list = r;
    if let Some(f) = &a.filter {
        field(p, r.x + 1, r.y, r.right() - 1, a.icons.search, f, "", a.filtering && a.popups.is_empty(), cursor);
        list.y += 1;
        list.height -= 1;
    }
    for (n, row) in a.side_rows.iter().enumerate().skip(a.side.top).take(list.height as usize) {
        let y = list.y + (n - a.side.top) as u16;
        let line = Rect::new(r.x, y, r.width, 1);
        let (x, end) = (r.x + 1, r.right() - 1);
        if !matches!(row, Side::Note(_)) {
            p.row(line, n == a.side.at && (a.focus == Focus::Side || !matches!(row, Side::Head(..))) && a.focus == Focus::Side, true);
            p.hits.push((line, Hit::Side(n)));
        }
        match row {
            Side::Head(key, title, count, note) => {
                let open = if a.shut.contains(key) && a.filter.is_none() { a.icons.shut } else { a.icons.open };
                let x = put(p.b, x, y, end, &format!("{open} "), fg(t.dim));
                let x = put(p.b, x, y, end, title, fg(t.blue).add_modifier(Modifier::BOLD));
                let x = put(p.b, x + 1, y, end, &count.to_string(), fg(t.dim));
                put_right(p.b, x + 1, y, end, note, fg(t.violet));
            }
            Side::Note(text) => {
                put(p.b, x + 2, y, end, text, fg(t.faint).add_modifier(Modifier::ITALIC));
            }
            Side::Local(i) | Side::Remote(i) => {
                let local = matches!(row, Side::Local(_));
                let Some(b) = (if local { a.refs.local.get(*i) } else { a.refs.remote.get(*i) }) else { continue };
                let have = !local && a.refs.local.iter().any(|l| l.upstream.as_deref() == Some(&b.refname()));
                let (icon, color) = if b.head { ("●", t.accent) } else if local { (a.icons.branch, t.soft) } else if !b.here { (a.icons.get, t.violet) } else if have { (a.icons.check, t.green) } else { (a.icons.cloud, t.blue) };
                let mut right = String::new();
                let mut color_right = t.faint;
                if b.ahead + b.behind > 0 {
                    color_right = t.yellow;
                    if b.ahead > 0 {
                        right += &format!("↑{}", b.ahead);
                    }
                    if b.behind > 0 {
                        right += &format!("↓{}", b.behind);
                    }
                } else if b.gone {
                    (right, color_right) = ("gone".into(), t.red);
                } else if b.stale {
                    (right, color_right) = ("deleted there".into(), t.red);
                } else if b.merged {
                    (right, color_right) = ("merged".into(), t.green);
                } else if b.time > 0 {
                    right = ago(b.time);
                }
                let stop = put_right(p.b, x + 6, y, end, &right, fg(color_right));
                let x = put(p.b, x + 1, y, end, &format!("{icon} "), fg(color));
                let name = if b.head { fg(t.accent).add_modifier(Modifier::BOLD) } else if !b.here || b.stale { fg(t.dim) } else { fg(t.text) };
                let x = put(p.b, x, y, stop - 1, &b.name, name);
                if let Some(pull) = a.pulls.iter().find(|q| q.branch == b.name).filter(|_| x + 6 < stop) {
                    put(p.b, x + 1, y, stop - 1, &format!("#{}", pull.number), fg(if pull.draft { t.dim } else { t.green }));
                }
            }
            Side::Pull(i) => {
                let q = &a.pulls[*i];
                let x = put(p.b, x + 1, y, end, &format!("{} ", a.icons.pull), fg(if q.draft { t.dim } else { t.green }));
                let x = put(p.b, x, y, end, &format!("#{} ", q.number), fg(t.soft));
                let x = put(p.b, x, y, end, &q.title, fg(t.text));
                put(p.b, x + 1, y, end, &q.author, fg(t.dim));
            }
            Side::Stash(i) => {
                let q = &a.refs.stashes[*i];
                let stop = put_right(p.b, x + 6, y, end, &ago(q.time), fg(t.faint));
                let x = put(p.b, x + 1, y, end, &format!("{} ", a.icons.stash), fg(t.yellow));
                let text = q.text.split_once(": ").map(|q| q.1).unwrap_or(&q.text);
                put(p.b, x, y, stop - 1, text, fg(t.text));
            }
            Side::Tree(i) => {
                let q = &a.refs.worktrees[*i];
                let x = put(p.b, x + 1, y, end, &format!("{} ", a.icons.tree), fg(t.cyan));
                let x = put(p.b, x, y, end, if q.branch.is_empty() { "no branch" } else { &q.branch }, fg(if q.current { t.accent } else { t.text }));
                let room = end.saturating_sub(x + 1) as usize;
                put(p.b, x + 1, y, end, &cut_path(&q.path, room), fg(t.dim));
            }
            Side::Tag(i) => {
                let q = &a.refs.tags[*i];
                let stop = put_right(p.b, x + 6, y, end, &ago(q.time), fg(t.faint));
                let x = put(p.b, x + 1, y, end, &format!("{} ", a.icons.tag), fg(t.yellow));
                put(p.b, x, y, stop - 1, &q.name, fg(t.text));
            }
        }
    }
    if a.drag.is_some_and(|d| p.hits.iter().any(|(r, h)| matches!(h, Hit::Side(n) if *n != d) && r.contains(a.mouse.into()))) {
        let name = match a.side_rows.get(a.drag.unwrap()) {
            Some(Side::Local(i)) => a.refs.local[*i].name.clone(),
            Some(Side::Remote(i)) => a.refs.remote[*i].refname(),
            _ => return,
        };
        p.pill(a.mouse.0 + 2, a.mouse.1, r.right() + 30, &name, t.ink, t.accent);
    }
}

// ---- The graph ----
struct Label {
    text: String,
    kind: u8, // 0 the current branch, 1 local, 2 remote, 3 tag
}
fn labels(a: &App) -> HashMap<&str, Vec<Label>> {
    let mut out: HashMap<&str, Vec<Label>> = HashMap::new();
    let r = &a.refs;
    for b in &r.local {
        let same = b.upstream.is_some() && b.ahead + b.behind == 0 && !b.gone;
        out.entry(&b.id).or_default().push(Label { text: if same { format!("{} {}", b.name, a.icons.cloud) } else { b.name.clone() }, kind: u8::from(!b.head) });
    }
    if r.branch.is_empty() && !r.head.is_empty() {
        out.entry(&r.head).or_default().insert(0, Label { text: "HEAD".into(), kind: 0 });
    }
    for b in r.remote.iter().filter(|b| b.here) {
        let name = b.refname();
        if !r.local.iter().any(|l| l.upstream.as_deref() == Some(&name) && l.id == b.id) {
            out.entry(&b.id).or_default().push(Label { text: format!("{} {name}", a.icons.cloud), kind: 2 });
        }
    }
    for g in &r.tags {
        out.entry(&g.id).or_default().push(Label { text: format!("{} {}", a.icons.tag, g.name), kind: 3 });
    }
    out
}

fn graph(p: &mut Pen, r: Rect) {
    let a = p.a;
    let t = &a.theme;
    p.hits.push((r, Hit::Focus(Focus::Main)));
    let mut list = r;
    if a.scope != Scope::All {
        let (what, name) = match &a.scope {
            Scope::One(n) => ("only", if n.len() == 40 { n[..7].to_string() } else { n.clone() }),
            Scope::Search(n) => ("search", n.clone()),
            Scope::File(n) => ("file", n.clone()),
            Scope::All => unreachable!(),
        };
        let x = put(p.b, r.x + 1, r.y, r.right(), &format!("{what} "), fg(t.dim));
        let x = put(p.b, x, r.y, r.right() - 12, &name, fg(t.accent).add_modifier(Modifier::BOLD));
        let n = format!("  {}{} commits", a.hist.commits.len(), if a.hist.end { "" } else { "+" });
        let x = put(p.b, x, r.y, r.right() - 10, &n, fg(t.dim));
        put(p.b, x + 2, r.y, r.right(), "esc for all", fg(t.faint));
        list.y += 1;
        list.height -= 1;
    }
    if a.rows() == 0 {
        let text = if let Some(e) = &a.hist.error { e.clone() } else if !a.hist.end { String::new() } else if matches!(a.scope, Scope::All) { "No commits yet. Press c to make the first one.".into() } else { "Nothing found".into() };
        put(p.b, list.x + 2, list.y + 1, list.right(), &text, fg(t.dim));
        return;
    }
    let wip = usize::from(a.wip());
    let labels = labels(a);
    let first = a.main.top;
    let last = (first + list.height as usize).min(a.rows());
    let flat = matches!(a.scope, Scope::Search(_) | Scope::File(_));
    let most = (list.width as usize / 3).clamp(4, 44);
    let lanes = if flat { 2 } else { (first..last).filter_map(|i| i.checked_sub(wip)).filter_map(|i| a.hist.rows.get(i)).map(|x| x.cells.len()).max().unwrap_or(1).clamp(1, most) + 1 };
    // The first picture draws itself from the top
    let shown = if a.set.animation { (a.began.elapsed().as_secs_f32() / 0.3).min(1.0) } else { 1.0 };
    let shown = ((1.0 - (1.0 - shown).powi(3)) * list.height as f32).ceil() as u16;
    let wide = list.width >= 76;
    for i in first..last {
        let y = list.y + (i - first) as u16;
        if y - list.y > shown {
            break;
        }
        let line = Rect::new(list.x, y, list.width, 1);
        let selected = i == a.main.at;
        p.row(line, selected, a.focus == Focus::Main);
        p.hits.push((line, Hit::Main(i)));
        let start = list.x + 1;
        let end = list.right() - 1;
        let text = start + lanes as u16;
        let Some(c) = a.commit_at(i) else {
            put(p.b, start, y, end, "○", fg(t.lanes[0]).add_modifier(Modifier::BOLD));
            let n = a.status.total();
            let doing = a.refs.doing.as_ref().map(|d| format!("Unfinished {d}")).unwrap_or_else(|| "Not committed yet".into());
            let x = put(p.b, text, y, end, &doing, fg(t.text).add_modifier(Modifier::ITALIC));
            let (staged, work) = (a.status.staged.len(), a.status.work.len());
            let mut x = put(p.b, x + 1, y, end, &format!(" {n} file{}", if n == 1 { "" } else { "s" }), fg(t.dim));
            if staged > 0 {
                x = put(p.b, x + 1, y, end, &format!("{staged} staged"), fg(t.green));
            }
            if work > 0 && staged > 0 {
                put(p.b, x + 1, y, end, &format!("{work} not"), fg(t.yellow));
            }
            continue;
        };
        let row = &a.hist.rows[i - wip];
        let is_head = *c.id == *a.refs.head;
        if flat {
            put(p.b, start, y, end, "●", fg(t.lanes[number_of(&c.author) % 8]));
        } else {
            for (k, cell) in row.cells.iter().enumerate().take(lanes - 1) {
                let ch = if is_head && cell.ch == '●' { '◆' } else { cell.ch };
                let clipped = k + 2 == lanes && row.cells.len() > lanes - 1;
                let mut buf = [0u8; 4];
                put(p.b, start + k as u16, y, end, if clipped { "…" } else { ch.encode_utf8(&mut buf) }, fg(t.lanes[cell.color as usize % 8]));
            }
        }
        // From the right: when, who
        let mut stop = put_right(p.b, end.saturating_sub(4), y, end, &format!("{:>4}", ago(c.time)), fg(t.dim)) - 1;
        let color = t.lanes[number_of(&c.author) % 8];
        if wide {
            let w = 14.min(list.width / 7);
            stop -= w;
            put(p.b, stop, y, stop + w, &c.author, fg(t.soft));
        }
        stop -= 3;
        put(p.b, stop, y, stop + 2, &initials(&c.author), fg(color).add_modifier(Modifier::BOLD));
        stop -= 1;
        // From the left: names, then the message
        let mut x = text;
        if let Some(names) = labels.get(&*c.id) {
            let room = text + (stop - text) * 3 / 5;
            for (k, l) in names.iter().enumerate() {
                let w = width(&l.text).min(34) as u16;
                if x + w + 2 > room && k > 0 {
                    x = put(p.b, x, y, stop, &format!("+{} ", names.len() - k), fg(t.dim));
                    break;
                }
                let (ink, back) = match l.kind {
                    0 => (t.ink, t.lanes[0]),
                    1 => (t.lanes[row.color as usize % 8], t.raised),
                    2 => (t.blue, t.raised),
                    _ => (t.yellow, t.raised),
                };
                x = p.pill(x, y, room.max(x + 8).min(stop), &cut(&l.text, 34), ink, back) + 1;
            }
        }
        let quiet = c.parents.len() > 1;
        let style = if is_head { fg(t.text).add_modifier(Modifier::BOLD) } else if quiet { fg(t.dim) } else { fg(t.text) };
        match c.subject.split_once(':').filter(|(k, _)| !quiet && k.len() < 24 && !k.is_empty() && !k.contains(' ')) {
            Some((kind, rest)) => {
                let x = put(p.b, x, y, stop, &format!("{kind}:"), fg(t.cyan));
                put(p.b, x, y, stop, rest, style);
            }
            None => {
                put(p.b, x, y, stop, &c.subject, style);
            }
        }
    }
    scrollbar(p, list, a.main.top, a.rows());
}

fn scrollbar(p: &mut Pen, r: Rect, top: usize, len: usize) {
    let high = r.height as usize;
    if len <= high || high < 4 {
        return;
    }
    let size = (high * high / len).max(1);
    let at = top * (high - size) / (len - high).max(1);
    for y in at..(at + size).min(high) {
        put(p.b, r.right() - 1, r.y + y as u16, r.right(), "▕", fg(p.a.theme.faint));
    }
}

// ---- What is in a commit ----
type Spans = Vec<(String, Style)>;
fn detail(p: &mut Pen, r: Rect) {
    let a = p.a;
    let t = &a.theme;
    p.hits.push((r, Hit::Focus(Focus::Detail)));
    let w = r.width.saturating_sub(2) as usize;
    let mut lines: Vec<(Spans, Option<usize>)> = vec![];
    let mut add = |s: Spans| lines.push((s, None));
    let s = &a.shown;
    if let Some(e) = &s.error {
        add(vec![(e.clone(), fg(t.red))]);
    }
    if s.key.is_empty() && s.title.is_none() {
        if a.wip() {
            add(vec![("Not committed yet".into(), fg(t.text).add_modifier(Modifier::BOLD))]);
            add(vec![]);
            for c in a.changes().iter().take(200) {
                add(vec![(format!("{} ", c.kind), fg(kind_color(a, c.kind))), (cut_path(&c.path, w.saturating_sub(2)), fg(if c.staged { t.green } else { t.soft }))]);
            }
            add(vec![]);
            add(vec![("enter".into(), fg(t.accent)), (" to look at them and commit".into(), fg(t.dim))]);
        }
        for (i, (spans, _)) in lines.iter().take(r.height as usize).enumerate() {
            spans_at(p.b, r.x + 1, r.y + i as u16, r.right(), spans);
        }
        return;
    }
    let Some(d) = &s.detail else { return };
    if let Some(title) = &s.title {
        add(vec![(cut(title, w), fg(t.text).add_modifier(Modifier::BOLD))]);
        if let Some((there, here)) = s.counts {
            add(vec![(format!("{here} commits "), fg(t.green)), ("it has and ".into(), fg(t.dim)), (format!("{there} "), fg(t.yellow)), ("it lacks".into(), fg(t.dim))]);
        }
    } else {
        let mut text = d.message.splitn(2, '\n');
        for l in wrap(text.next().unwrap_or(""), w) {
            add(vec![(l, fg(t.text).add_modifier(Modifier::BOLD))]);
        }
        add(vec![]);
        let color = t.lanes[number_of(&d.author) % 8];
        add(vec![(a.icons.left.into(), fg(color)), (initials(&d.author), fg(t.ink).bg(color).add_modifier(Modifier::BOLD)), (a.icons.right.into(), fg(color)), (format!(" {} ", d.author), fg(t.text)), (ago_long(d.time), fg(t.dim))]);
        let mut second = vec![(d.id[..d.id.len().min(10)].to_string(), fg(t.accent))];
        if d.committer != d.author && !d.committer.is_empty() {
            second.push((format!("  by {}", d.committer), fg(t.dim)));
        }
        match d.signed {
            'G' | 'U' => second.push(("  signed".into(), fg(t.green))),
            'B' | 'R' => second.push(("  bad signature".into(), fg(t.red))),
            _ => {}
        }
        if d.parents.len() > 1 {
            second.push((format!("  joins {}", d.parents.iter().map(|x| &x[..7]).collect::<Vec<_>>().join(" and ")), fg(t.dim)));
        }
        add(second);
        let names: Vec<Spans> = labels(a).remove(d.id.as_str()).unwrap_or_default().into_iter().map(|l| vec![(l.text, fg(if l.kind == 0 { t.accent } else { t.blue }))]).collect();
        for n in names.into_iter().take(4) {
            add(n);
        }
        let body = text.next().unwrap_or("").trim();
        if !body.is_empty() {
            add(vec![]);
            for l in wrap(body, w) {
                add(vec![(l, fg(t.soft))]);
            }
        }
    }
    let (plus, minus) = d.files.iter().fold((0, 0), |x, f| (x.0 + f.add, x.1 + f.del));
    add(vec![]);
    add(vec![(format!("{} file{}  ", d.files.len(), if d.files.len() == 1 { "" } else { "s" }), fg(t.blue).add_modifier(Modifier::BOLD)), (format!("+{plus} "), fg(t.green)), (format!("−{minus}"), fg(t.red))]);
    let most = d.files.iter().map(|f| f.add + f.del).max().unwrap_or(1).max(1);
    for (i, f) in d.files.iter().enumerate() {
        let size = if f.binary { "binary".into() } else { format!("+{} −{}", f.add, f.del) };
        let bar = if w > 46 { 5 } else { 0 };
        let name = w.saturating_sub(4 + width(&size) + bar);
        let mut s: Spans = vec![(format!("{} ", f.kind), fg(kind_color(a, f.kind)))];
        let path = cut_path(&f.path, name);
        let (dir, base) = path.rsplit_once('/').map(|(d, b)| (format!("{d}/"), b.to_string())).unwrap_or((String::new(), path.clone()));
        s.push((dir, fg(t.dim)));
        s.push((base, fg(t.text)));
        s.push((" ".repeat(name.saturating_sub(width(&path)) + 1), Style::new()));
        s.push((size, fg(t.dim)));
        if bar > 0 && !f.binary {
            let n = ((f.add + f.del) as f32 / most as f32 * 4.0).ceil() as u32;
            let g = if f.add + f.del == 0 { 0 } else { (n as f32 * f.add as f32 / (f.add + f.del) as f32).round() as u32 };
            s.push((" ".into(), Style::new()));
            s.push(("■".repeat(g as usize), fg(t.green)));
            s.push(("■".repeat((n - g.min(n)) as usize), fg(t.red)));
        }
        lines.push((s, Some(i)));
    }
    let high = r.height as usize;
    let mut top = s.list.top.min(lines.len().saturating_sub(high));
    if s.list.at == 1 {
        let at = lines.iter().position(|l| l.1 == Some(s.file)).unwrap_or(0);
        top = if at >= high { (at + 3).min(lines.len()).saturating_sub(high) } else { 0 };
    }
    for (n, (spans, file)) in lines.iter().enumerate().skip(top).take(high) {
        let y = r.y + (n - top) as u16;
        if let Some(i) = file {
            let line = Rect::new(r.x, y, r.width, 1);
            p.row(line, *i == s.file && (a.focus == Focus::Detail || matches!(a.cover, Cover::Diff(_))), a.focus == Focus::Detail);
            p.hits.push((line, Hit::Shown(*i)));
        }
        spans_at(p.b, r.x + 1, y, r.right(), spans);
    }
    scrollbar(p, r, top, lines.len());
}
fn spans_at(b: &mut Buffer, x: u16, y: u16, end: u16, spans: &Spans) -> u16 {
    spans.iter().fold(x, |x, (s, st)| if s.is_empty() { x } else { put(b, x, y, end, s, *st) })
}
fn kind_color(a: &App, kind: char) -> Color {
    let t = &a.theme;
    match kind {
        'A' | '?' => t.green,
        'D' => t.red,
        'R' | 'C' => t.violet,
        'U' => t.red,
        _ => t.blue,
    }
}

// ---- Diffs ----
fn work(p: &mut Pen, r: Rect) {
    let a = p.a;
    match &a.diff {
        Some(d) => diff(p, r, d, true),
        None => {
            p.hits.push((r, Hit::Focus(Focus::Side)));
            let (x, y) = (r.x + r.width / 2, r.y + r.height / 2);
            let t = &a.theme;
            put(p.b, x.saturating_sub(10), y, r.right(), "Everything is committed", fg(t.dim));
            if let Some(b) = a.refs.local.iter().find(|b| b.head && b.ahead > 0) {
                let text = format!("{} commit{} to push", b.ahead, if b.ahead == 1 { "" } else { "s" });
                put(p.b, x.saturating_sub(10), y + 1, r.right(), &text, fg(t.green));
            }
        }
    }
}

fn diff(p: &mut Pen, r: Rect, d: &DiffView, live: bool) {
    let a = p.a;
    let t = &a.theme;
    let focused = a.focus == Focus::Main;
    p.hits.push((r, Hit::Focus(Focus::Main)));
    let staged = matches!(d.what, Diffed::Staged { .. });
    let x = put(p.b, r.x + 1, r.y, r.right(), &cut_path(&d.path, r.width.saturating_sub(24) as usize), fg(t.text).add_modifier(Modifier::BOLD));
    let note = if !live { "" } else if staged { "staged" } else if matches!(d.what, Diffed::New { .. }) { "new" } else { "not staged" };
    let x = put(p.b, x + 1, r.y, r.right(), note, fg(if staged { t.green } else { t.yellow }));
    if !live {
        put_right(p.b, x + 1, r.y, r.right() - 1, "esc to go back", fg(t.faint));
    }
    let list = Rect::new(r.x, r.y + 1, r.width, r.height - 1);
    if d.diff.lines.is_empty() {
        put(p.b, r.x + 1, r.y + 2, r.right(), if d.loading { "" } else { "No difference in its lines" }, fg(t.dim));
        return;
    }
    let digits = d.diff.lines.iter().rev().take(400).map(|l| l.old.max(l.new)).max().unwrap_or(1).max(d.diff.lines.iter().map(|l| l.new).max().unwrap_or(1)).to_string().len().max(2);
    let (from, to) = d.chosen();
    for (n, l) in d.diff.lines.iter().enumerate().skip(d.list.top).take(list.height as usize) {
        let y = list.y + (n - d.list.top) as u16;
        let line = Rect::new(r.x, y, r.width, 1);
        p.hits.push((line, Hit::Line(n)));
        let end = r.right() - 1;
        if l.kind == Kind::File && d.diff.headers.len() == 1 {
            // Its name stands above already
            let count = |k: Kind| d.diff.lines.iter().filter(|l| l.kind == k).count();
            let x = put(p.b, r.x + 1, y, end, &format!("+{} ", count(Kind::Add)), fg(t.green));
            put(p.b, x, y, end, &format!("−{}", count(Kind::Del)), fg(t.red));
            continue;
        }
        if matches!(l.kind, Kind::File | Kind::Meta) {
            put(p.b, r.x + 1, y, end, &l.text, if l.kind == Kind::File { fg(t.soft).add_modifier(Modifier::BOLD) } else { fg(t.faint) });
            continue;
        }
        let back = match l.kind {
            Kind::Add => t.add,
            Kind::Del => t.del,
            _ => Color::Reset,
        };
        let numbers = (digits * 2 + 3) as u16;
        if back != Color::Reset {
            fill(p.b, Rect::new(r.x + 1 + numbers, y, r.width - 1 - numbers, 1), back);
        }
        if n == d.list.at && focused {
            fill(p.b, Rect::new(r.x, y, 1 + numbers, 1), t.select);
        }
        if live && focused && n >= from && n <= to {
            put(p.b, r.x, y, end, "▎", fg(t.accent));
        }
        if l.kind == Kind::Hunk {
            let x = put(p.b, r.x + 1, y, end, &format!("{} ", "┄".repeat(numbers as usize - 1)), fg(t.edge));
            put(p.b, x, y, end, &l.text, fg(t.violet));
            if live && n == from && d.mark.is_none() {
                let mut e = end;
                for (text, cmd) in [("discard", Cmd::Discard), (if staged { "unstage" } else { "stage" }, Cmd::Stage)] {
                    if staged && cmd == Cmd::Discard {
                        continue;
                    }
                    let w = text.len() as u16 + 2;
                    e = e.saturating_sub(w);
                    p.button(e, y, e + w, text, Hit::Do(cmd));
                    e = e.saturating_sub(1);
                }
            }
            continue;
        }
        let number = |v: u32| if v == 0 { " ".repeat(digits) } else { format!("{v:>digits$}") };
        put(p.b, r.x + 1, y, end, &format!("{} {}", number(l.old), number(l.new)), fg(t.faint));
        let (sign, color) = match l.kind {
            Kind::Add => ("+", t.green),
            Kind::Del => ("-", t.red),
            _ => (" ", t.dim),
        };
        let x = put(p.b, r.x + 1 + numbers, y, end, &format!("{sign} "), fg(color));
        let strong = l.changed.map(|c| (c, if l.kind == Kind::Add { t.add_strong } else { t.del_strong }));
        code(p, x, y, end, &d.path, &l.text, d.aside, strong);
    }
    scrollbar(p, list, d.list.top, d.diff.lines.len());
}

/// A line of code with colors, from column `aside` on.
fn code(p: &mut Pen, x: u16, y: u16, end: u16, path: &str, text: &str, aside: usize, strong: Option<((usize, usize), Color)>) {
    let t = &p.a.theme;
    let mut col = 0usize;
    let mut x = x;
    let long = text.len() > 2000; // minified: colors would cost more than they help
    let parts = if long { vec![(0, text.len(), Tone::Plain)] } else { tones(path, text) };
    for (from, to, tone) in parts {
        let style = fg(match tone {
            Tone::Plain => t.text,
            Tone::Word => t.accent,
            Tone::Text => t.green,
            Tone::Number => t.violet,
            Tone::Note => t.dim,
            Tone::Name => t.blue,
            Tone::Mark => t.soft,
        });
        for (i, c) in text[from..to].char_indices() {
            let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            col += w;
            if col <= aside || w == 0 {
                continue;
            }
            if x as usize + w > end as usize {
                return;
            }
            let mut style = style;
            if let Some(((a, b), color)) = strong {
                if from + i >= a && from + i < b {
                    style = style.bg(color);
                }
            }
            let mut buf = [0u8; 4];
            p.b.set_stringn(x, y, c.encode_utf8(&mut buf), w, style);
            x += w as u16;
        }
    }
}

// ---- Who wrote it ----
fn blame(p: &mut Pen, r: Rect) {
    let a = p.a;
    let t = &a.theme;
    let Cover::Blame(b) = &a.cover else { return };
    p.hits.push((r, Hit::Focus(Focus::Main)));
    let x = put(p.b, r.x + 1, r.y, r.right(), &b.path, fg(t.text).add_modifier(Modifier::BOLD));
    if let Some(at) = &b.at {
        put(p.b, x + 1, r.y, r.right(), &format!("at {}", &at[..at.len().min(7)]), fg(t.accent));
    }
    // Old to new, as a legend
    let mut e = r.right() - 1;
    e = put_right(p.b, r.x, r.y, e, " new", fg(t.faint));
    for c in t.heat.iter().skip(1).rev() {
        e -= 1;
        put(p.b, e, r.y, e + 1, "■", fg(*c));
    }
    put_right(p.b, r.x, r.y, e, "old ", fg(t.faint));
    if b.loading {
        return;
    }
    let list = Rect::new(r.x, r.y + 1, r.width, r.height - 1);
    let gutter = if r.width > 110 { 46 } else if r.width > 70 { 28 } else { 12 };
    let digits = b.blame.lines.len().to_string().len();
    let chosen = b.blame.lines.get(b.list.at).map(|l| l.commit);
    for (n, l) in b.blame.lines.iter().enumerate().skip(b.list.top).take(list.height as usize) {
        let y = list.y + (n - b.list.top) as u16;
        let line = Rect::new(r.x, y, r.width, 1);
        p.row(line, n == b.list.at, a.focus == Focus::Main);
        p.hits.push((line, Hit::Line(n)));
        let c = &b.blame.commits[l.commit];
        let fresh = c.id.starts_with("00000000");
        let age = (c.time - b.span.0) as f32 / (b.span.1 - b.span.0).max(1) as f32;
        let heat = if fresh { t.green } else { t.heat[1 + (age * 4.99).clamp(0.0, 4.0) as usize] };
        put(p.b, r.x, y, r.right(), if Some(l.commit) == chosen { "█" } else { "▌" }, fg(heat));
        let first = n == b.list.top || b.blame.lines[n - 1].commit != l.commit;
        if first {
            let end = r.x + gutter;
            let x = put(p.b, r.x + 2, y, end, &format!("{:>4} ", if fresh { "—".into() } else { ago(c.time) }), fg(t.dim));
            let x = put(p.b, x, y, end, &initials(&c.author), fg(t.lanes[number_of(&c.author) % 8]).add_modifier(Modifier::BOLD));
            if gutter > 12 {
                put(p.b, x + 1, y, end - 1, if fresh { "not committed yet" } else { &c.subject }, fg(if Some(l.commit) == chosen { t.text } else { t.dim }));
            }
        }
        let x = put(p.b, r.x + gutter, y, r.right(), &format!("{:>digits$} ", n + 1), fg(t.faint));
        code(p, x, y, r.right() - 1, &b.path, &l.text.replace('\t', "    "), 0, None);
    }
    scrollbar(p, list, b.list.top, b.blame.lines.len());
}

// ---- Changes ----
fn files(p: &mut Pen, r: Rect) {
    let a = p.a;
    let t = &a.theme;
    p.hits.push((r, Hit::Focus(Focus::Side)));
    let all = a.changes();
    if all.is_empty() {
        put(p.b, r.x + 2, r.y + 1, r.right(), "Nothing has changed", fg(t.dim));
        return;
    }
    // Headlines stand between the files, so rows and files are not the same number
    let mut rows: Vec<(Option<usize>, &str)> = vec![];
    let mut now = "";
    for (i, c) in all.iter().enumerate() {
        let part = if c.conflict { "Conflicts" } else if c.staged { "Staged" } else { "Changes" };
        if part != now {
            rows.push((None, part));
            now = part;
        }
        rows.push((Some(i), part));
    }
    let at = rows.iter().position(|x| x.0 == Some(a.files.at)).unwrap_or(0);
    let high = r.height as usize;
    let top = if at + 2 > high { (at + 2).min(rows.len()).saturating_sub(high) } else { 0 };
    for (n, (file, part)) in rows.iter().enumerate().skip(top).take(high) {
        let y = r.y + (n - top) as u16;
        let line = Rect::new(r.x, y, r.width, 1);
        let end = r.right() - 1;
        let Some(i) = file else {
            let count = all.iter().filter(|c| (if c.conflict { "Conflicts" } else if c.staged { "Staged" } else { "Changes" }) == *part).count();
            let x = put(p.b, r.x + 1, y, end, part, fg(if *part == "Conflicts" { t.red } else { t.blue }).add_modifier(Modifier::BOLD));
            put(p.b, x + 1, y, end, &count.to_string(), fg(t.dim));
            continue;
        };
        let c = &all[*i];
        p.row(line, *i == a.files.at, a.focus == Focus::Side);
        p.hits.push((line, Hit::File(*i)));
        let check = Rect::new(r.x, y, 4, 1);
        p.hits.push((check, Hit::Stage(*i)));
        let (icon, color) = if c.conflict { (a.icons.warn, t.red) } else if c.staged { (a.icons.on, t.green) } else { (a.icons.off, if p.over(check) { t.text } else { t.faint }) };
        let x = put(p.b, r.x + 1, y, end, &format!("{icon} "), fg(color));
        let (dir, base) = c.path.rsplit_once('/').unwrap_or(("", &c.path));
        put_right(p.b, x, y, end, &c.kind.to_string().replace('?', "new"), fg(kind_color(a, c.kind)));
        let end = end - if c.kind == '?' { 4 } else { 2 };
        let gone = c.kind == 'D';
        let x = put(p.b, x, y, end, base, if gone { fg(t.dim).add_modifier(Modifier::CROSSED_OUT) } else { fg(t.text) });
        let room = end.saturating_sub(x + 1) as usize;
        if !dir.is_empty() && room > 3 {
            put(p.b, x + 1, y, end, &cut_path(dir, room), fg(t.faint));
        }
    }
}

fn message(p: &mut Pen, r: Rect, cursor: &mut Option<(u16, u16)>) {
    let a = p.a;
    let t = &a.theme;
    if r.height < 4 {
        return;
    }
    let live = a.focus == Focus::Text;
    let edge = if live { t.accent } else { t.edge };
    frame(p.b, Rect::new(r.x, r.y, r.width, r.height - 1), edge);
    p.hits.push((Rect::new(r.x, r.y, r.width, r.height - 1), Hit::Focus(Focus::Text)));
    put(p.b, r.x + 2, r.y, r.right(), if a.amend { " Amend the last commit " } else { " Message " }, fg(if live { t.accent } else { t.soft }));
    let first = a.message.lines.first().map(|l| width(l)).unwrap_or(0);
    if first > 0 {
        put_right(p.b, r.x, r.y, r.right() - 2, &format!(" {first} "), fg(if first > 72 { t.red } else if first > 50 { t.yellow } else { t.dim }));
    }
    let high = r.height as usize - 3;
    let top = (a.message.row + 1).saturating_sub(high);
    if a.message.is_empty() && !live {
        put(p.b, r.x + 2, r.y + 1, r.right() - 1, "What did you do?  c", fg(t.faint));
    }
    for (i, l) in a.message.lines.iter().enumerate().skip(top).take(high) {
        let y = r.y + 1 + (i - top) as u16;
        let here = i == a.message.row;
        typed(p.b, r.x + 2, y, r.right() - 1, l, if here { a.message.col } else { 0 }, fg(t.text), live && here && a.popups.is_empty(), cursor);
    }
    let y = r.bottom() - 1;
    let n = a.status.staged.len();
    let what = if a.amend { "Amend".to_string() } else if n > 0 { format!("Commit {n}") } else { "Commit all".into() };
    let x = p.button(r.x + 1, y, r.right(), &format!("{} {what}", a.icons.check), Hit::Commit);
    let x = p.button(x + 1, y, r.right(), if a.amend { "new instead" } else { "amend" }, Hit::Do(Cmd::Amend));
    p.button(x + 1, y, r.right(), "stash", Hit::Do(Cmd::Stash));
}

fn frame(b: &mut Buffer, r: Rect, color: Color) {
    if r.width < 2 || r.height < 2 {
        return;
    }
    let w = r.width as usize - 2;
    put(b, r.x, r.y, r.right(), &format!("╭{}╮", "─".repeat(w)), fg(color));
    put(b, r.x, r.bottom() - 1, r.right(), &format!("╰{}╯", "─".repeat(w)), fg(color));
    for y in r.y + 1..r.bottom() - 1 {
        put(b, r.x, y, r.right(), "│", fg(color));
        put(b, r.right() - 1, y, r.right(), "│", fg(color));
    }
}

// ---- All branches as a table ----
fn table(p: &mut Pen, r: Rect, cursor: &mut Option<(u16, u16)>) {
    let a = p.a;
    let t = &a.theme;
    let rows = a.table_rows();
    let (x, end) = (r.x + 1, r.right() - 1);
    let away = a.refs.remote.iter().filter(|b| !b.here).count();
    let mut top = put(p.b, x, r.y, end, &format!("{} branches", rows.len()), fg(t.text).add_modifier(Modifier::BOLD));
    if away > 0 {
        top = put(p.b, top + 2, r.y, end, &format!("{} {away} only on the server, space gets one", a.icons.get), fg(t.violet));
    }
    if let Some(f) = &a.filter {
        field(p, top + 3, r.y, end, a.icons.search, f, "", a.filtering && a.popups.is_empty(), cursor);
    }
    let w = r.width as usize;
    let long = rows.iter().map(|b| width(&b.refname())).max().unwrap_or(10);
    let name = (long + 3).clamp(12, (w / 3).max(14)) as u16;
    let (bars, who, when, state) = (if w > 120 { 26u16 } else { 0 }, if w > 90 { 16u16 } else { 0 }, 6u16, if w > 60 { 16u16 } else { 0 });
    let mut cols = vec![(x, "Branch", 1)];
    let mut e = end - state;
    cols.push((e, "State", 9));
    e -= bars;
    if bars > 0 {
        cols.push((e + 7, "Behind and ahead", 3));
    }
    e -= when;
    cols.push((e + 1, "When", 0));
    e -= who;
    if who > 0 {
        cols.push((e, "Who", 2));
    }
    for (x, title, sort) in cols {
        let at = Rect::new(x, r.y + 1, title.len() as u16, 1);
        let color = if a.sort == sort || (sort < 9 && p.over(at)) { t.accent } else { t.dim };
        put(p.b, x, r.y + 1, end, title, fg(color));
        if sort < 9 {
            p.hits.push((at, Hit::Sort(sort)));
        }
    }
    let list = Rect::new(r.x, r.y + 2, r.width, r.height.saturating_sub(2));
    for (n, b) in rows.iter().enumerate().skip(a.table.top).take(list.height as usize) {
        let y = list.y + (n - a.table.top) as u16;
        let line = Rect::new(r.x, y, r.width, 1);
        p.row(line, n == a.table.at, true);
        p.hits.push((line, Hit::Row(n)));
        let (icon, color) = if b.head { ("●", t.accent) } else if b.remote.is_none() { (a.icons.branch, t.green) } else if b.here { (a.icons.cloud, t.blue) } else { (a.icons.get, t.violet) };
        let at = put(p.b, x, y, end, &format!("{icon} "), fg(color));
        let style = if b.head { fg(t.accent).add_modifier(Modifier::BOLD) } else if b.here { fg(t.text) } else { fg(t.dim) };
        let at = put(p.b, at, y, x + name, &b.refname(), style);
        let mut at = at.max(x + name) + 1;
        if let Some(q) = a.pulls.iter().find(|q| q.branch == b.name) {
            at = p.pill(at, y, e, &format!("#{}", q.number), t.green, t.raised) + 1;
        }
        put(p.b, at, y, e.saturating_sub(1), if b.here { &b.subject } else { "not downloaded yet" }, fg(if b.here { t.soft } else { t.faint }));
        if who > 0 {
            put(p.b, e, y, e + who - 1, &b.author, fg(t.lanes[number_of(&b.author) % 8]));
        }
        if b.here {
            put_right(p.b, e + who, y, e + who + when - 1, &ago(b.time), fg(t.dim));
        }
        let mut s = e + who + when;
        if bars > 0 {
            if let Some((ahead, behind)) = a.versus_of(b).filter(|_| b.name != a.refs.default) {
                // Each ten times more is a bit longer, so that 3 and 3000 both fit
                let size = |n: u32| if n == 0 { 0 } else { ((n as f32 + 1.0).log2()).ceil().min(6.0) as usize };
                let short = |n: u32| if n > 9999 { "9k+".into() } else { n.to_string() };
                put_right(p.b, s, y, s + 5, &short(behind), fg(if behind > 0 { t.dim } else { t.faint }));
                put_right(p.b, s + 6, y, s + 12, &"━".repeat(size(behind)), fg(t.faint));
                put(p.b, s + 12, y, end, "┃", fg(t.edge));
                put(p.b, s + 13, y, end, &"━".repeat(size(ahead)), fg(t.accent));
                put(p.b, s + 20, y, s + 25, &short(ahead), fg(if ahead > 0 { t.text } else { t.faint }));
            } else if b.name == a.refs.default {
                put(p.b, s + 7, y, s + bars, "the default", fg(t.faint));
            }
            s += bars;
        }
        if state > 0 {
            let (text, color) = if b.head {
                ("you are here", t.accent)
            } else if b.gone {
                ("gone on server", t.red)
            } else if b.stale {
                ("deleted there", t.red)
            } else if b.merged || (b.name != a.refs.default && b.here && a.versus_of(b).is_some_and(|v| v.0 == 0 && v.1 > 0)) {
                ("merged", t.green)
            } else if !b.here {
                ("only on server", t.violet)
            } else if b.remote.is_some() {
                ("not a local one", t.dim)
            } else if b.upstream.is_none() {
                ("only here", t.yellow)
            } else {
                ("", t.dim)
            };
            let text = if text.is_empty() && b.ahead + b.behind > 0 { format!("↑{} ↓{}", b.ahead, b.behind) } else if text.is_empty() { "up to date".into() } else { text.to_string() };
            put(p.b, s, y, end, &text, fg(color));
        }
    }
    scrollbar(p, list, a.table.top, rows.len());
}

// ---- A year of work ----
fn pulse(p: &mut Pen, r: Rect) {
    let a = p.a;
    let t = &a.theme;
    let (x, end) = (r.x + 2, r.right() - 1);
    let Some(s) = &a.pulse else {
        put(p.b, x, r.y + 1, end, "Counting …", fg(t.dim));
        return;
    };
    let y = r.y + 1;
    let at = put(p.b, x, y, end, &format!("{}", s.total), fg(t.accent).add_modifier(Modifier::BOLD));
    let at = put(p.b, at + 1, y, end, "commits in a year by ", fg(t.text));
    let at = put(p.b, at, y, end, &s.people.len().to_string(), fg(t.accent).add_modifier(Modifier::BOLD));
    let at = put(p.b, at + 1, y, end, if s.people.len() == 1 { "person" } else { "people" }, fg(t.text));
    if s.streak > 1 {
        put(p.b, at + 3, y, end, &format!("{} days in a row", s.streak), fg(t.green));
    }
    // The calendar
    let weeks = s.days.len().div_ceil(7);
    let fit = ((end - x).saturating_sub(5) / 2) as usize;
    let skip = weeks.saturating_sub(fit);
    let most = s.days.iter().copied().max().unwrap_or(1).max(1) as f32;
    let top = y + 3;
    let mut month = 0;
    let mut free = 0;
    for w in skip..weeks {
        let col = x + 4 + ((w - skip) * 2) as u16;
        let (m, _) = month_of(s.first + w as i64 * 7);
        if m != month && col >= free {
            let name = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][m as usize - 1];
            free = put(p.b, col, top - 1, end, name, fg(t.dim)) + 1;
            month = m;
        }
        for d in 0..7 {
            if let Some(&n) = s.days.get(w * 7 + d) {
                let level = if n == 0 { 0 } else { 1 + ((n as f32).ln_1p() / most.ln_1p() * 4.0).round().clamp(0.0, 4.0) as usize };
                let at = Rect::new(col, top + d as u16, 2, 1);
                put(p.b, col, at.y, end, "■", fg(t.heat[level]));
                if p.over(at) {
                    let (m, day) = month_of(s.first + (w * 7 + d) as i64);
                    put(p.b, x + 4, top + 7, end, &format!("{day}.{m}.  {n} commit{}", if n == 1 { "" } else { "s" }), fg(t.text));
                }
                p.hits.push((at, Hit::Inside));
            }
        }
    }
    for (d, name) in [(0, "Mon"), (2, "Wed"), (4, "Fri"), (6, "Sun")] {
        put(p.b, x, top + d, end, name, fg(t.dim));
    }
    // Three columns below
    let y = top + 9;
    let col = (r.width - 4) / 3;
    let high = r.bottom().saturating_sub(y + 1) as usize;
    if high < 2 {
        return;
    }
    put(p.b, x, y, x + col, "People", fg(t.blue).add_modifier(Modifier::BOLD));
    let most = s.people.first().map(|x| x.1).unwrap_or(1).max(1);
    for (i, (name, n)) in s.people.iter().take(high).enumerate() {
        let y = y + 1 + i as u16;
        put(p.b, x, y, x + 16, name, fg(t.text));
        let bar = (*n as usize * (col as usize).saturating_sub(26) / most as usize).max(1);
        let at = put(p.b, x + 17, y, x + col, &"▆".repeat(bar), fg(t.lanes[number_of(name) % 8]));
        put(p.b, at + 1, y, x + col, &n.to_string(), fg(t.dim));
    }
    let x2 = x + col + 2;
    put(p.b, x2, y, x2 + col, "Hours", fg(t.blue).add_modifier(Modifier::BOLD));
    let most = s.hours.iter().copied().max().unwrap_or(1).max(1);
    let deep = high.saturating_sub(2).clamp(1, 6);
    let blocks = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    for (h, n) in s.hours.iter().enumerate() {
        let full = *n as usize * deep * 8 / most as usize;
        for l in 0..deep {
            let part = full.saturating_sub((deep - 1 - l) * 8).min(8);
            put(p.b, x2 + h as u16, y + 1 + l as u16, x2 + col, blocks[part], fg(if (9..18).contains(&h) { t.blue } else { t.accent }));
        }
    }
    put(p.b, x2, y + 1 + deep as u16, x2 + col, "0     6     12    18   23", fg(t.dim));
    let x3 = x2 + col + 2;
    put(p.b, x3, y, end, "Changed most in 3 months", fg(t.blue).add_modifier(Modifier::BOLD));
    for (i, (name, n)) in s.files.iter().take(high).enumerate() {
        let y = y + 1 + i as u16;
        put_right(p.b, x3, y, x3 + 4, &n.to_string(), fg(t.accent));
        put(p.b, x3 + 5, y, end, &cut_path(name, end.saturating_sub(x3 + 5) as usize), fg(t.soft));
    }
}

// ---- Windows on top ----
fn popup(p: &mut Pen, all: Rect, index: usize, cursor: &mut Option<(u16, u16)>) {
    let a = p.a;
    let t = &a.theme;
    let top_one = index + 1 == a.popups.len();
    let room = all.width.saturating_sub(4) as usize;
    let place = |b: &mut Buffer, hits: &mut Hits, w: usize, h: usize, at: Option<(u16, u16)>, title: &str| {
        let (w, h) = ((w as u16).min(all.width), (h as u16).min(all.height));
        let (x, y) = at.map(|(x, y)| (x.min(all.right() - w), if y + 1 + h > all.bottom() { y.saturating_sub(h).max(all.y) } else { y + 1 })).unwrap_or((all.x + (all.width - w) / 2, all.y + (all.height - h) / 3));
        let r = Rect::new(x, y, w, h);
        wipe(b, r);
        frame(b, r, t.edge);
        put(b, x + 2, y, r.right() - 1, &format!(" {} ", cut(title, w.saturating_sub(6) as usize)), fg(t.accent).add_modifier(Modifier::BOLD));
        if top_one {
            hits.push((r, Hit::Inside));
        }
        r
    };
    match &a.popups[index] {
        Popup::Menu(m) => {
            let found = m.found();
            let keys = m.items.iter().map(|i| width(&i.key)).max().unwrap_or(1).max(1);
            let widest = m.items.iter().map(|i| keys + 3 + width(&i.title) + if i.note.is_empty() { 0 } else { width(&i.note) + 2 }).max().unwrap_or(20);
            let w = (widest + 4).max(width(&m.title) + 6).max(if m.text.is_empty() { 0 } else { 54 }).clamp(30, room.min(96).max(30));
            let text: Vec<String> = m.text.iter().flat_map(|l| wrap(l, w - 4)).collect();
            let search = usize::from(m.search.is_some()) * 2;
            let head = text.len() + usize::from(!text.is_empty()) + search;
            let high = m.items.len().min((all.height as usize).saturating_sub(head + 4)).max(1);
            let r = place(p.b, &mut p.hits, w, head + high + 2, m.place, &m.title);
            let mut y = r.y + 1;
            for l in &text {
                put(p.b, r.x + 2, y, r.right() - 2, l, fg(t.soft));
                y += 1;
            }
            y += u16::from(!text.is_empty());
            if let Some(s) = &m.search {
                field(p, r.x + 2, y, r.right() - 2, a.icons.search, s, "type to search", top_one, cursor);
                y += 2;
            }
            let mut list = m.list;
            list.high = high;
            list.follow(found.len());
            for (n, i) in found.iter().enumerate().skip(list.top).take(high) {
                let i = &m.items[*i];
                let line = Rect::new(r.x + 1, y, r.width - 2, 1);
                let over = top_one && line.contains(a.mouse.into()) && a.set.mouse;
                if n == list.at || over {
                    fill(p.b, line, if n == list.at { t.select } else { t.over });
                    if t.select == Color::Black && n == list.at {
                        p.b.set_style(line, Style::new().add_modifier(Modifier::REVERSED));
                    }
                }
                put(p.b, r.x + 2, y, r.right() - 2, &format!("{:>keys$}", i.key), fg(t.accent).add_modifier(Modifier::BOLD));
                let x = put(p.b, r.x + 4 + keys as u16, y, r.right() - 2, &i.title, fg(if i.danger { t.red } else { t.text }));
                put(p.b, x + 2, y, r.right() - 2, &i.note, fg(t.dim));
                if top_one {
                    p.hits.push((line, Hit::Popup(n)));
                }
                y += 1;
            }
            scrollbar(p, Rect::new(r.x, r.bottom() - 1 - high as u16, r.width, high as u16), list.top, found.len());
        }
        Popup::Input { title, hint, area, .. } => {
            let w = 72.min(room);
            let n = area.lines.len().clamp(1, 10);
            let r = place(p.b, &mut p.hits, w, n + 3, None, title);
            let top = (area.row + 1).saturating_sub(n);
            for (i, l) in area.lines.iter().enumerate().skip(top).take(n) {
                let here = i == area.row;
                typed(p.b, r.x + 2, r.y + 1 + (i - top) as u16, r.right() - 2, l, if here { area.col } else { 0 }, fg(t.text), here && top_one, cursor);
            }
            put(p.b, r.x + 2, r.bottom() - 2, r.right() - 2, hint, fg(t.faint));
        }
        Popup::Text { title, lines, top } => {
            let w = (lines.iter().map(|l| width(l)).max().unwrap_or(20) + 4).clamp(40, room.min(130).max(40));
            let all_lines: Vec<String> = lines.iter().skip(*top).flat_map(|l| if l.is_empty() { vec![String::new()] } else { wrap(l, w - 4) }).collect();
            let high = all_lines.len().clamp(1, (all.height as usize).saturating_sub(6).max(1));
            let r = place(p.b, &mut p.hits, w, high + 3, None, title);
            for (i, l) in all_lines.iter().take(high).enumerate() {
                let color = if l.starts_with('✓') { t.green } else if l.starts_with('✕') || l.starts_with("error") || l.starts_with("fatal") { t.red } else { t.soft };
                put(p.b, r.x + 2, r.y + 1 + i as u16, r.right() - 2, l, fg(color));
            }
            put(p.b, r.x + 2, r.bottom() - 2, r.right() - 2, "esc close   y copy", fg(t.faint));
        }
        Popup::Plan(plan) => {
            let w = room.min(110);
            let high = plan.items.len().min((all.height as usize).saturating_sub(7)).max(1);
            let r = place(p.b, &mut p.hits, w, high + 5, None, "Rearrange commits");
            let len = plan.items.len();
            let mut list = List { at: len - 1 - plan.list.at.min(len - 1), top: 0, high };
            list.follow(len);
            for n in list.top..(list.top + high).min(len) {
                let i = len - 1 - n;
                let (what, c, text) = &plan.items[i];
                let y = r.y + 1 + (n - list.top) as u16;
                let line = Rect::new(r.x + 1, y, r.width - 2, 1);
                if n == list.at {
                    fill(p.b, line, t.select);
                }
                if top_one {
                    p.hits.push((line, Hit::Popup(i)));
                }
                let (word, color) = match what {
                    Do::Pick => ("keep", t.green),
                    Do::Squash => ("join", t.blue),
                    Do::Fixup => ("join, drop text", t.violet),
                    Do::Drop => ("drop", t.red),
                };
                put(p.b, r.x + 2, y, r.x + 18, word, fg(color).add_modifier(Modifier::BOLD));
                let mark = if matches!(what, Do::Squash | Do::Fixup) { "╰ " } else { "● " };
                let x = put(p.b, r.x + 18, y, r.right(), mark, fg(color));
                let x = put(p.b, x, y, r.right(), &format!("{} ", &c.id[..7]), fg(t.dim));
                let subject = text.as_ref().map(|t| t.lines().next().unwrap_or("")).unwrap_or(&c.subject);
                let mut style = fg(if text.is_some() { t.yellow } else { t.text });
                if *what == Do::Drop {
                    style = fg(t.dim).add_modifier(Modifier::CROSSED_OUT);
                }
                put(p.b, x, y, r.right() - 2, subject, style);
            }
            let y = r.bottom() - 3;
            let mut x = r.x + 2;
            for (k, h) in [("p", "keep"), ("s", "join with the one below"), ("f", "join, drop text"), ("d", "drop"), ("r", "message"), ("J K", "move"), ("enter", "do it"), ("esc", "leave it")] {
                if x + (k.len() + h.len()) as u16 + 3 > r.right() {
                    break;
                }
                x = put(p.b, x, y + 1, r.right() - 1, k, fg(t.accent)) + 1;
                x = put(p.b, x, y + 1, r.right() - 1, h, fg(t.dim)) + 2;
            }
        }
    }
}
