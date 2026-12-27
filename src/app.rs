//! What is on the screen, and what every command does.

use crate::diff::{self, Diff};
use crate::git::*;
use crate::history::{History, Scope};
use crate::keys::{self, Cmd, Ctx, KEYS};
use crate::ops::{self, Back, Kind, Op, Outcome, Step, Undo, git};
use crate::pulse::{self, Pulse};
use crate::text::{Area, ago_long, fuzzy, now};
use crate::theme::{Icons, Settings, Theme};
use ratatui::layout::Rect;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub enum Msg {
    Term(crossterm::event::Event),
    /// Files changed: true for the repository itself, false for the files in it.
    Files(bool),
    Refs(Box<Refs>),
    Status(Status),
    Server { remote: String, answer: Result<(Vec<(String, String)>, Option<String>), String> },
    Commits { turn: u32, part: Vec<Commit>, end: bool, error: Option<String> },
    Detail { key: String, detail: Result<Box<Detail>, String>, counts: Option<(u32, u32)> },
    Diff { turn: u64, text: String, diff: Diff },
    Blame { path: String, at: Option<String>, answer: Result<Blame, String> },
    Versus(HashMap<String, (u32, u32)>),
    Pulls(Vec<Pull>),
    Pulse(Box<Pulse>),
    Done { op: Box<Op>, outcome: Outcome },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    Graph,
    Changes,
    Branches,
    Pulse,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Focus {
    Side,
    Main,
    Detail,
    Text,
}

/// A place in a list, and what part of the list is on the screen.
#[derive(Clone, Copy, Default)]
pub struct List {
    pub at: usize,
    pub top: usize,
    pub high: usize,
}
impl List {
    pub fn step(&mut self, by: isize, len: usize) {
        self.at = (self.at as isize + by).clamp(0, len.saturating_sub(1) as isize) as usize;
        self.follow(len);
    }
    pub fn go(&mut self, to: usize, len: usize) {
        self.at = to.min(len.saturating_sub(1));
        self.follow(len);
    }
    /// Move the visible part to where the selection is, with some rows to spare.
    pub fn follow(&mut self, len: usize) {
        let high = self.high.max(1);
        let spare = (high / 6).min(4);
        if self.at < self.top + spare {
            self.top = self.at.saturating_sub(spare);
        } else if self.at + spare + 1 > self.top + high {
            self.top = self.at + spare + 1 - high;
        }
        self.top = self.top.min(len.saturating_sub(high));
    }
    pub fn scroll(&mut self, by: isize, len: usize) {
        let high = self.high.max(1);
        self.top = (self.top as isize + by).clamp(0, len.saturating_sub(high) as isize) as usize;
        self.at = self.at.clamp(self.top, (self.top + high - 1).min(len.saturating_sub(1)).max(self.top));
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Side {
    /// key, title, how many, a note
    Head(String, String, usize, String),
    Local(usize),
    Remote(usize),
    Pull(usize),
    Stash(usize),
    Tree(usize),
    Tag(usize),
    Note(String),
}

pub struct DiffView {
    pub what: Diffed,
    pub path: String,
    pub text: String,
    pub diff: Diff,
    pub list: List,
    pub mark: Option<usize>,
    pub aside: usize,
    pub turn: u64,
    pub loading: bool,
    /// Go to this line of the new file once it is there.
    pub want: Option<u32>,
}
impl DiffView {
    fn new(what: Diffed, path: &str) -> DiffView {
        DiffView { what, path: path.into(), text: String::new(), diff: Diff::default(), list: List::default(), mark: None, aside: 0, turn: 0, loading: true, want: None }
    }
    /// The marked lines, or the part the selection is in.
    pub fn chosen(&self) -> (usize, usize) {
        let at = self.list.at;
        if let Some(m) = self.mark {
            return (m.min(at), m.max(at));
        }
        let hunk = self.diff.lines.get(at).map(|l| l.hunk).unwrap_or(0);
        let same = |l: &diff::Line| l.hunk == hunk && l.kind != diff::Kind::File && l.kind != diff::Kind::Meta;
        let from = self.diff.lines.iter().position(same).unwrap_or(0);
        let to = self.diff.lines.iter().rposition(same).unwrap_or(0);
        (from, to)
    }
    pub fn line(&self) -> u32 {
        let l = self.diff.lines.iter().skip(self.list.at).find(|l| l.new > 0);
        l.map(|l| l.new).unwrap_or(1)
    }
}

pub struct BlameView {
    pub path: String,
    pub at: Option<String>,
    pub blame: Blame,
    pub list: List,
    pub loading: bool,
    /// From the oldest to the newest commit.
    pub span: (i64, i64),
    before: Vec<(Option<String>, String, usize)>,
}

pub enum Cover {
    None,
    Diff(Box<DiffView>),
    Blame(Box<BlameView>),
}

/// The commit, stash or comparison whose files are listed on the right.
#[derive(Default)]
pub struct Shown {
    pub key: String,
    pub detail: Option<Detail>,
    pub error: Option<String>,
    pub from: Option<String>,
    pub to: String,
    pub title: Option<String>,
    pub counts: Option<(u32, u32)>,
    pub list: List,
    pub file: usize,
}

#[derive(Clone)]
pub enum Then {
    Nothing,
    Cmd(Cmd),
    Op(Box<Op>),
    Type(What, String, String, String),
    Terminal(Vec<String>),
    Scope(Scope),
}
#[derive(Clone)]
pub enum What {
    NewBranch(String),
    Rename(String),
    Tag(String),
    StashAll(Vec<String>),
    Git,
    Reword(String),
    Search,
    Worktree(String, bool),
    RebaseWord(usize),
}
#[derive(Clone)]
pub struct Item {
    pub key: String,
    pub title: String,
    pub note: String,
    pub then: Then,
    pub danger: bool,
}
pub fn item(key: &str, title: impl Into<String>, note: impl Into<String>, then: Then) -> Item {
    Item { key: key.into(), title: title.into(), note: note.into(), then, danger: false }
}
#[derive(Clone)]
pub struct Menu {
    pub title: String,
    pub text: Vec<String>,
    pub items: Vec<Item>,
    pub list: List,
    /// Typing looks for an entry, instead of using its key.
    pub search: Option<Area>,
    pub place: Option<(u16, u16)>,
}
impl Menu {
    pub fn new(title: impl Into<String>, items: Vec<Item>) -> Menu {
        Menu { title: title.into(), text: vec![], items, list: List::default(), search: None, place: None }
    }
    pub fn found(&self) -> Vec<usize> {
        let want = self.search.as_ref().map(|s| s.text()).unwrap_or_default();
        if want.is_empty() {
            return (0..self.items.len()).collect();
        }
        let mut hits: Vec<(usize, usize)> = self.items.iter().enumerate().filter_map(|(i, x)| fuzzy(&want, &format!("{} {}", x.title, x.note)).map(|s| (s, i))).collect();
        hits.sort();
        hits.into_iter().map(|(_, i)| i).collect()
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do {
    Pick,
    Squash,
    Fixup,
    Drop,
}
#[derive(Clone)]
pub struct Plan {
    pub base: String,
    /// Oldest first, as git wants them. Shown the other way round.
    pub items: Vec<(Do, Commit, Option<String>)>,
    pub list: List,
}
#[derive(Clone)]
pub enum Popup {
    Menu(Menu),
    Input { title: String, hint: String, area: Area, what: What },
    Text { title: String, lines: Vec<String>, top: usize },
    Plan(Plan),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    View(View),
    Side(usize),
    Main(usize),
    File(usize),
    Shown(usize),
    Line(usize),
    Row(usize),
    Do(Cmd),
    Focus(Focus),
    Stage(usize),
    Popup(usize),
    Inside,
    Commit,
    Sort(usize),
}

pub struct Server {
    pub names: Vec<(String, String)>,
    pub time: i64,
    pub error: Option<String>,
    pub asking: bool,
}

pub struct App {
    pub repo: Repo,
    pub set: Settings,
    pub theme: Theme,
    pub icons: Icons,
    pub tx: Sender<Msg>,
    pub refs: Refs,
    pub status: Status,
    pub server: HashMap<String, Server>,
    pub pulls: Vec<Pull>,
    pub view: View,
    pub focus: Focus,
    pub cover: Cover,
    pub alone: bool,
    pub side: List,
    pub side_rows: Vec<Side>,
    pub shut: HashSet<String>,
    pub filter: Option<Area>,
    pub filtering: bool,
    pub hist: History,
    pub main: List,
    pub scope: Scope,
    pub shown: Shown,
    pub files: List,
    pub diff: Option<Box<DiffView>>,
    pub message: Area,
    /// The last message that went into a commit, for when that is undone.
    committed: Area,
    /// On the way to the first commit of all, while the history is still being read.
    to_end: bool,
    /// How many undos there were when the conflict began. What came later goes with it.
    conflict: Option<usize>,
    pub amend: bool,
    pub table: List,
    pub sort: usize,
    pub versus: HashMap<String, (u32, u32)>,
    pub pulse: Option<Box<Pulse>>,
    pub popups: Vec<Popup>,
    pub undos: Vec<Undo>,
    pub log: Vec<String>,
    pub busy: Vec<String>,
    pub toast: Option<(String, bool, Instant)>,
    pub mouse: (u16, u16),
    pub hits: Vec<(Rect, Hit)>,
    pub cursor: Option<(u16, u16)>,
    pub began: Instant,
    pub embed: Option<String>,
    pub terminal: Option<Vec<String>>,
    pub editor: Option<(String, u32)>,
    pub quit: bool,
    pub narrow: bool,
    pub drag: Option<usize>,
    click: (Option<Hit>, Instant),
    turn: u64,
    context: u32,
    spaces: bool,
    want: Option<Instant>,
    want_status: Instant,
    status_time: Duration,
    again: Option<(Instant, bool)>,
    reading: (bool, bool),
    go_to: Option<String>,
    loaded: (String, String),
}

fn s(x: &[&str]) -> Vec<String> {
    x.iter().map(|x| x.to_string()).collect()
}

impl App {
    pub fn new(repo: Repo, set: Settings, tx: Sender<Msg>, embed: Option<String>) -> App {
        let theme = Theme::named(&set.theme);
        let icons = Icons::new(set.nerd);
        let draft = std::fs::read_to_string(repo.dir.join("GITTER_MSG")).unwrap_or_default();
        let mut server = HashMap::new();
        for line in std::fs::read_to_string(repo.common.join("gitter-branches")).unwrap_or_default().lines() {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() == 3 {
                let s = server.entry(f[0].to_string()).or_insert(Server { names: vec![], time: 0, error: None, asking: false });
                if f[1] == "time" { s.time = f[2].parse().unwrap_or(0) } else { s.names.push((f[1].to_string(), f[2].to_string())) }
            }
        }
        App {
            repo, theme, icons, tx, refs: Refs::default(), status: Status::default(), server, pulls: vec![], view: View::Graph, focus: Focus::Main, cover: Cover::None, alone: false, side: List::default(), side_rows: vec![],
            shut: ["Tags".to_string()].into(), filter: None, filtering: false, hist: History::default(), main: List::default(), scope: Scope::All, shown: Shown::default(), files: List::default(), diff: None, message: Area::new(&draft), committed: Area::default(), conflict: None, to_end: false, amend: false,
            table: List::default(), sort: 0, versus: HashMap::new(), pulse: None, popups: vec![], undos: vec![], log: vec![], busy: vec![], toast: None, mouse: (0, 0), hits: vec![], cursor: None, began: Instant::now(), embed, terminal: None,
            editor: None, quit: false, narrow: false, drag: None, click: (None, Instant::now()), turn: 0, context: 3, spaces: false, want: None, want_status: Instant::now(), status_time: Duration::ZERO, again: None, reading: (false, false), go_to: None, loaded: Default::default(), set,
        }
    }

    fn later(&self, work: impl FnOnce(Repo) -> Msg + Send + 'static) {
        let (repo, tx) = (self.repo.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work(repo));
        });
    }

    // ---- Reading ----
    pub fn start(&mut self) {
        self.read_refs();
        self.read_status();
        if self.set.server {
            self.ask_server(false);
        }
        if self.set.pulls {
            self.later(|r| Msg::Pulls(r.pulls()));
        }
    }
    fn read_refs(&mut self) {
        if !self.reading.0 {
            self.reading.0 = true;
            self.later(|r| Msg::Refs(Box::new(r.refs())));
        }
    }
    fn read_status(&mut self) {
        if !self.reading.1 {
            self.reading.1 = true;
            self.want_status = Instant::now();
            self.later(|r| Msg::Status(r.status()));
        }
    }
    pub fn refresh(&mut self) {
        self.read_refs();
        self.read_status();
    }
    /// The names of all branches, from every remote.
    pub fn ask_server(&mut self, always: bool) {
        let remotes = if self.refs.remotes.is_empty() { self.repo.read(&["remote"]).unwrap_or_default().lines().map(String::from).collect() } else { self.refs.remotes.clone() };
        for remote in remotes {
            let s = self.server.entry(remote.clone()).or_insert(Server { names: vec![], time: 0, error: None, asking: false });
            if s.asking || (!always && now() - s.time < 60) {
                continue;
            }
            s.asking = true;
            self.later(move |r| {
                let answer = r.server_branches(&remote);
                Msg::Server { remote, answer }
            });
        }
    }

    fn remember_server(&self) {
        let mut out = String::new();
        for (remote, s) in &self.server {
            out += &format!("{remote}\ttime\t{}\n", s.time);
            for (id, name) in &s.names {
                out += &format!("{remote}\t{id}\t{name}\n");
            }
        }
        let _ = std::fs::write(self.repo.common.join("gitter-branches"), out);
    }

    fn with_server(&mut self) {
        let mut list: Vec<(String, Vec<(String, String)>)> = self.server.iter().filter(|(r, s)| s.time > 0 && self.refs.remotes.contains(r)).map(|(r, s)| (r.clone(), s.names.clone())).collect();
        list.sort();
        for (remote, names) in list {
            self.refs.add_server(&remote, &names);
        }
        self.make_side();
    }

    pub fn wip(&self) -> bool {
        self.scope == Scope::All && (self.status.total() > 0 || self.refs.doing.is_some())
    }
    pub fn rows(&self) -> usize {
        self.hist.commits.len() + usize::from(self.wip())
    }
    /// The commit in a row of the graph; None is the row for changes.
    pub fn commit_at(&self, row: usize) -> Option<&Commit> {
        if self.wip() {
            row.checked_sub(1).and_then(|i| self.hist.commits.get(i))
        } else {
            self.hist.commits.get(row)
        }
    }
    fn selected_commit(&self) -> Option<Commit> {
        self.commit_at(self.main.at).cloned()
    }

    fn load_history(&mut self) {
        let keep = self.selected_commit().map(|c| c.id.to_string());
        self.hist.start(&self.repo, &self.scope, &self.refs, self.wip(), &self.tx);
        if self.go_to.is_none() {
            self.go_to = keep.filter(|_| self.main.at > 0);
        }
        self.loaded = (self.picture(), format!("{:?}", self.scope));
    }
    /// Changes when a branch or tag moves.
    fn picture(&self) -> String {
        let r = &self.refs;
        let mut out = format!("{} {}", r.head, r.branch);
        for b in r.local.iter().chain(r.remote.iter().filter(|b| b.here)) {
            out += &b.id;
        }
        for t in &r.tags {
            out += &t.id;
        }
        out
    }

    pub fn message(&mut self, m: Msg) {
        match m {
            Msg::Term(_) => {}
            Msg::Files(git) => {
                // While something writes a lot, look less often than it takes to look
                let wait = Duration::from_millis(120).max(self.status_time * 4);
                let git = git || self.again.is_some_and(|a| a.1);
                self.again = Some((self.again.map(|a| a.0).unwrap_or(Instant::now() + wait), git));
            }
            Msg::Refs(refs) => {
                self.reading.0 = false;
                let first = self.refs.remotes.is_empty() && self.refs.head.is_empty();
                self.refs = *refs;
                self.with_server();
                if (self.picture(), format!("{:?}", self.scope)) != self.loaded {
                    self.load_history();
                    self.versus.clear();
                }
                if self.view == View::Branches && self.versus.is_empty() {
                    self.read_versus();
                }
                if first && matches!(self.scope, Scope::All) && self.side.at == 0 {
                    self.side.at = 1;
                }
                self.keep_places();
            }
            Msg::Status(status) => {
                self.reading.1 = false;
                self.status_time = self.want_status.elapsed();
                if status != self.status {
                    let was = self.wip();
                    let at = self.file().cloned();
                    self.status = status;
                    if self.wip() != was {
                        self.hist.redraw(self.wip());
                        self.main.at = if self.wip() { self.main.at + usize::from(self.main.at > 0) } else { self.main.at.saturating_sub(1) };
                    }
                    if let Some(old) = at {
                        // The file moves to another part of the list when it is staged: stay at this place
                        let all = self.changes();
                        if let Some(i) = all.iter().position(|c| c.path == old.path && c.staged == old.staged) {
                            self.files.at = i;
                        }
                    }
                    self.keep_places();
                }
                self.show_change(false);
            }
            Msg::Server { remote, answer } => {
                let s = self.server.entry(remote.clone()).or_insert(Server { names: vec![], time: 0, error: None, asking: false });
                s.asking = false;
                match answer {
                    Ok((names, default)) => {
                        s.names = names;
                        s.time = now();
                        s.error = None;
                        if let Some(d) = default.filter(|_| remote == "origin" || self.refs.default.is_empty()) {
                            self.refs.default = d;
                        }
                        self.with_server();
                        self.remember_server();
                    }
                    Err(e) => s.error = Some(e),
                }
            }
            Msg::Commits { turn, part, end, error } => {
                if turn != self.hist.turn {
                    return;
                }
                self.hist.add(part, end);
                self.hist.error = error;
                if let Some(id) = self.go_to.clone() {
                    if let Some(i) = self.hist.find(&id) {
                        self.go_to = None;
                        let len = self.rows();
                        self.main.go(i + usize::from(self.wip()), len);
                    } else if !end && self.hist.commits.len() < 60_000 {
                        self.hist.more();
                    } else {
                        self.go_to = None;
                    }
                }
                if self.to_end {
                    let len = self.rows();
                    self.main.go(len, len);
                    self.to_end = !end;
                    if !end {
                        return self.hist.more();
                    }
                }
                self.selected();
            }
            Msg::Detail { key, detail, counts } => {
                if key == self.shown.key {
                    match detail {
                        Ok(d) => self.shown.detail = Some(*d),
                        Err(e) => self.shown.error = Some(e),
                    }
                    self.shown.counts = counts;
                }
            }
            Msg::Diff { turn, text, diff } => {
                let v = match &mut self.cover {
                    Cover::Diff(v) if v.turn == turn => Some(v),
                    _ => self.diff.as_mut().filter(|v| v.turn == turn),
                };
                if let Some(v) = v {
                    v.text = text;
                    v.diff = diff;
                    v.loading = false;
                    let len = v.diff.lines.len();
                    if let Some(want) = v.want.take() {
                        v.list.at = v.diff.lines.iter().position(|l| l.new >= want).unwrap_or(0);
                    } else if v.list.at == 0 {
                        v.list.at = v.diff.hunks.first().map(|h| h.0).unwrap_or(0);
                    }
                    v.list.go(v.list.at, len);
                    v.mark = v.mark.filter(|&m| m < len);
                }
            }
            Msg::Blame { path, at, answer } => {
                if let Cover::Blame(v) = &mut self.cover {
                    if v.path == path && v.at == at {
                        v.loading = false;
                        match answer {
                            Ok(b) => {
                                let times = b.commits.iter().map(|c| c.time);
                                v.span = (times.clone().min().unwrap_or(0), times.max().unwrap_or(0));
                                v.blame = b;
                                v.list.go(v.list.at, v.blame.lines.len());
                                self.selected();
                            }
                            Err(e) => {
                                self.cover = Cover::None;
                                self.fail("Blame", &e);
                            }
                        }
                    }
                }
            }
            Msg::Versus(v) => self.versus = v,
            Msg::Pulls(p) => {
                self.pulls = p;
                self.make_side();
            }
            Msg::Pulse(p) => self.pulse = Some(p),
            Msg::Done { op, outcome } => self.done(*op, outcome),
        }
    }

    /// Work that waits for a certain time. Gives back when to come again.
    pub fn tick(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if self.want.is_some_and(|t| t <= now) {
            self.want = None;
            self.read_shown();
        }
        if let Some((t, git)) = self.again.filter(|a| a.0 <= now) {
            if !self.reading.1 && self.busy.is_empty() {
                self.again = None;
                self.read_status();
                if git {
                    self.read_refs();
                }
            } else {
                self.again = Some((t.max(now) + Duration::from_millis(60), git));
            }
        }
        if self.toast.as_ref().is_some_and(|t| t.2 <= now) {
            self.toast = None;
        }
        [self.want, self.again.map(|a| a.0), self.toast.as_ref().map(|t| t.2)].into_iter().flatten().min()
    }

    // ---- The list of branches ----
    pub fn make_side(&mut self) {
        let at = self.side_rows.get(self.side.at).cloned().map(|r| self.side_name(&r));
        let want = self.filter.as_ref().map(|f| f.text().to_lowercase()).unwrap_or_default();
        let hit = |name: &str| want.is_empty() || fuzzy(&want, name).is_some();
        let mut rows = vec![];
        let r = &self.refs;
        let mut part = |key: &str, title: String, note: String, list: Vec<Side>, always: bool| {
            if list.is_empty() && !always {
                return;
            }
            let count = list.iter().filter(|x| !matches!(x, Side::Note(_))).count();
            rows.push(Side::Head(key.into(), title, count, note));
            if !self.shut.contains(key) || !want.is_empty() {
                rows.extend(list);
            }
        };
        let local: Vec<Side> = r.local.iter().enumerate().filter(|(_, b)| hit(&b.name)).map(|(i, _)| Side::Local(i)).collect();
        part("Local", "Local".into(), String::new(), local, want.is_empty());
        for remote in &r.remotes {
            let mine = |b: &Branch| b.remote.as_ref() == Some(remote) && hit(&b.name);
            let mut list: Vec<Side> = r.remote.iter().enumerate().filter(|(_, b)| mine(b) && b.here).map(|(i, _)| Side::Remote(i)).collect();
            let away: Vec<Side> = r.remote.iter().enumerate().filter(|(_, b)| mine(b) && !b.here).map(|(i, _)| Side::Remote(i)).collect();
            let s = self.server.get(remote);
            let note = match s {
                Some(s) if s.error.is_some() => "no answer".into(),
                _ if !away.is_empty() => format!("{} not here", away.len()),
                _ => String::new(),
            };
            if !away.is_empty() {
                list.push(Side::Note(format!("on the server only · {}", away.len())));
                list.extend(away);
            }
            part(remote, remote.clone(), note, list, want.is_empty());
        }
        part("Pulls", "Pull requests".into(), String::new(), self.pulls.iter().enumerate().filter(|(_, p)| hit(&p.title) || hit(&p.branch)).map(|(i, _)| Side::Pull(i)).collect(), false);
        part("Stashes", "Stashes".into(), String::new(), r.stashes.iter().enumerate().filter(|(_, x)| hit(&x.text)).map(|(i, _)| Side::Stash(i)).collect(), false);
        if r.worktrees.len() > 1 {
            part("Trees", "Worktrees".into(), String::new(), r.worktrees.iter().enumerate().filter(|(_, x)| hit(&x.path)).map(|(i, _)| Side::Tree(i)).collect(), false);
        }
        part("Tags", "Tags".into(), String::new(), r.tags.iter().enumerate().filter(|(_, x)| hit(&x.name)).map(|(i, _)| Side::Tag(i)).collect(), false);
        self.side_rows = rows;
        if let Some(name) = at {
            if let Some(i) = self.side_rows.iter().position(|r| self.side_name(r) == name) {
                self.side.at = i;
            }
        }
        self.side.go(self.side.at, self.side_rows.len());
    }
    fn side_name(&self, row: &Side) -> String {
        match row {
            Side::Head(k, ..) => format!("head {k}"),
            Side::Local(i) => format!("local {}", self.refs.local.get(*i).map(|b| b.name.as_str()).unwrap_or("")),
            Side::Remote(i) => format!("remote {}", self.refs.remote.get(*i).map(|b| b.refname()).unwrap_or_default()),
            Side::Pull(i) => format!("pull {i}"),
            Side::Stash(i) => format!("stash {}", self.refs.stashes.get(*i).map(|b| b.id.as_str()).unwrap_or("")),
            Side::Tree(i) => format!("tree {i}"),
            Side::Tag(i) => format!("tag {}", self.refs.tags.get(*i).map(|b| b.name.as_str()).unwrap_or("")),
            Side::Note(n) => n.clone(),
        }
    }
    /// Local and remote branches for the table, sorted.
    pub fn table_rows(&self) -> Vec<&Branch> {
        let want = self.filter.as_ref().map(|f| f.text()).unwrap_or_default();
        let r = &self.refs;
        // A remote branch that you have as a local one is the same line
        let mut all: Vec<&Branch> = r.local.iter().chain(r.remote.iter().filter(|b| !r.local.iter().any(|l| l.upstream.as_deref() == Some(&b.refname())))).filter(|b| fuzzy(&want, &format!("{} {}", b.refname(), b.author)).is_some()).collect();
        match self.sort {
            1 => all.sort_by_key(|b| b.name.to_lowercase()),
            2 => all.sort_by_key(|b| (b.author.is_empty(), b.author.to_lowercase(), std::cmp::Reverse(b.time))),
            3 => all.sort_by_key(|b| std::cmp::Reverse(self.versus_of(b).map(|v| v.0))),
            _ => all.sort_by_key(|b| (!b.head, !b.here, std::cmp::Reverse(b.time))),
        }
        all
    }
    pub fn versus_of(&self, b: &Branch) -> Option<(u32, u32)> {
        let name = if b.remote.is_some() { format!("refs/remotes/{}", b.refname()) } else { format!("refs/heads/{}", b.name) };
        self.versus.get(&name).copied()
    }
    fn read_versus(&self) {
        let trunk = self.refs.trunk();
        self.later(move |r| Msg::Versus(r.versus(&trunk)));
    }

    // ---- What is selected ----
    pub fn changes(&self) -> Vec<Change> {
        let (c, w): (Vec<Change>, Vec<Change>) = self.status.work.iter().cloned().partition(|c| c.conflict);
        c.into_iter().chain(self.status.staged.iter().cloned()).chain(w).collect()
    }
    pub fn file(&self) -> Option<&Change> {
        let conflicts = self.status.conflicts();
        let i = self.files.at;
        if i < conflicts {
            self.status.work.get(i)
        } else if i < conflicts + self.status.staged.len() {
            self.status.staged.get(i - conflicts)
        } else {
            self.status.work.get(i - self.status.staged.len())
        }
    }
    fn side_branch(&self) -> Option<&Branch> {
        if self.view == View::Branches {
            return self.table_rows().get(self.table.at).copied();
        }
        match self.side_rows.get(self.side.at)? {
            Side::Local(i) => self.refs.local.get(*i),
            Side::Remote(i) => self.refs.remote.get(*i),
            _ => None,
        }
    }
    pub fn ctx(&self) -> Option<Ctx> {
        match (self.view, self.focus) {
            (View::Branches, _) => self.side_branch().map(|b| if b.remote.is_some() { Ctx::Remote } else { Ctx::Local }),
            (View::Graph, Focus::Side) => match self.side_rows.get(self.side.at)? {
                Side::Local(_) => Some(Ctx::Local),
                Side::Remote(_) => Some(Ctx::Remote),
                Side::Pull(_) => Some(Ctx::Pull),
                Side::Stash(_) => Some(Ctx::Stash),
                Side::Tree(_) => Some(Ctx::Tree),
                Side::Tag(_) => Some(Ctx::Tag),
                _ => None,
            },
            (View::Graph, Focus::Main) => match &self.cover {
                Cover::Diff(_) => Some(Ctx::ReadDiff),
                Cover::Blame(_) => Some(Ctx::Blame),
                Cover::None if self.rows() == 0 => None,
                Cover::None => Some(if self.commit_at(self.main.at).is_some() { Ctx::Commit } else { Ctx::Wip }),
            },
            (View::Graph, Focus::Detail) => Some(Ctx::CommitFile),
            (View::Changes, Focus::Side) => (self.status.total() > 0).then_some(Ctx::Change),
            (View::Changes, Focus::Main) => self.diff.is_some().then_some(Ctx::WorkDiff),
            _ => None,
        }
    }
    /// The file that a command is about, with a line in it.
    fn path(&self) -> Option<(String, u32)> {
        match self.ctx()? {
            Ctx::Change => self.file().map(|c| (c.path.clone(), 1)),
            Ctx::CommitFile => self.shown.detail.as_ref()?.files.get(self.shown.file).map(|f| (f.path.clone(), 1)),
            Ctx::WorkDiff => self.diff.as_ref().map(|d| (d.path.clone(), d.line())),
            Ctx::ReadDiff => match &self.cover {
                Cover::Diff(d) => Some((d.path.clone(), d.line())),
                _ => None,
            },
            Ctx::Blame => match &self.cover {
                Cover::Blame(b) => Some((b.path.clone(), b.list.at as u32 + 1)),
                _ => None,
            },
            _ => None,
        }
    }

    /// The selection moved: show what belongs to it, but only when it rests for a moment.
    pub fn selected(&mut self) {
        let near = self.main.top + self.main.high + 200;
        if self.view == View::Graph && near > self.rows() {
            self.hist.more();
        }
        let (key, from, to, title) = match (self.view, self.focus, &self.cover) {
            (View::Graph, _, Cover::Blame(b)) => match b.blame.lines.get(b.list.at) {
                Some(l) => (b.blame.commits[l.commit].id.clone(), None, b.blame.commits[l.commit].id.clone(), None),
                None => return,
            },
            (View::Graph, Focus::Side, _) => match self.side_rows.get(self.side.at) {
                Some(Side::Stash(i)) => self.refs.stashes.get(*i).map(|x| (x.id.clone(), None, x.id.clone(), None)).unwrap(),
                _ => return,
            },
            (View::Graph, Focus::Main, Cover::None) if self.shown.title.is_none() => match self.selected_commit() {
                Some(c) => (c.id.to_string(), None, c.id.to_string(), None),
                None if self.wip() => (String::new(), None, String::new(), None),
                None => return,
            },
            _ => return,
        };
        self.show(key, from, to, title);
    }
    fn show(&mut self, key: String, from: Option<String>, to: String, title: Option<String>) {
        if key == self.shown.key {
            return;
        }
        // The old one stays until the new one is there, otherwise the screen flickers
        let old = self.shown.detail.take().filter(|_| !key.is_empty());
        self.shown = Shown { key, from, to, title, detail: old, ..Default::default() };
        self.want = Some(Instant::now() + Duration::from_millis(40));
    }
    fn read_shown(&mut self) {
        let (key, from, to) = (self.shown.key.clone(), self.shown.from.clone(), self.shown.to.clone());
        if key.is_empty() {
            return;
        }
        self.later(move |r| match from {
            None => Msg::Detail { detail: r.detail(&to).map(Box::new), key, counts: None },
            Some(from) => {
                let counts = r.read(&["rev-list", "--left-right", "--count", &format!("{from}...{to}")]).ok().and_then(|c| {
                    let mut n = c.split_whitespace().filter_map(|x| x.parse().ok());
                    Some((n.next()?, n.next()?))
                });
                let base = r.read(&["merge-base", &from, &to]).map(|b| b.trim().to_string()).unwrap_or(from);
                let d = Detail { id: to.clone(), files: r.files(Some(&base), &to), parents: vec![base], ..Default::default() };
                Msg::Detail { key, detail: Ok(Box::new(d)), counts }
            }
        });
    }

    fn load_diff(&mut self, mut v: DiffView) -> Box<DiffView> {
        self.turn += 1;
        v.turn = self.turn;
        let (what, turn, context, spaces) = (v.what.clone(), v.turn, self.context, self.spaces);
        self.later(move |r| {
            let text = r.diff(&what, context, spaces);
            let diff = diff::parse(&text);
            Msg::Diff { turn, text, diff }
        });
        Box::new(v)
    }
    /// The diff of the selected file in the list of changes.
    pub fn show_change(&mut self, always: bool) {
        if self.view != View::Changes || (self.narrow && self.focus != Focus::Main) {
            return;
        }
        let Some(c) = self.file().cloned() else {
            self.diff = None;
            if self.focus == Focus::Main {
                self.focus = Focus::Side;
            }
            return;
        };
        let what = if c.kind == '?' {
            Diffed::New { path: c.path.clone() }
        } else if c.staged {
            Diffed::Staged { path: c.path.clone(), old: c.old.clone() }
        } else {
            Diffed::Work { path: c.path.clone(), conflict: c.conflict }
        };
        let mut v = DiffView::new(what, &c.path);
        if let Some(old) = self.diff.take() {
            if old.what == v.what {
                v = *old; // the same file: read it again and stay at the place
                v.mark = v.mark.filter(|_| !always);
            } else {
                v.diff = old.diff;
                v.text = old.text;
                v.loading = true;
                if self.focus == Focus::Main {
                    v.list.high = old.list.high;
                }
            }
        }
        self.diff = Some(self.load_diff(v));
    }
    /// The diff of the selected file of a commit, over the graph.
    fn open_file(&mut self) {
        let Some(f) = self.shown.detail.as_ref().and_then(|d| d.files.get(self.shown.file)).cloned() else { return };
        let d = self.shown.detail.as_ref().unwrap();
        let from = d.parents.first().cloned();
        let high = self.main.high;
        let mut v = DiffView::new(Diffed::Commits { from, to: d.id.clone(), path: Some(f.path.clone()), old: f.old.clone() }, &f.path);
        v.list.high = high;
        self.cover = Cover::Diff(self.load_diff(v));
    }
    pub fn open_blame(&mut self, path: String, at: Option<String>, line: u32) {
        let mut before = vec![];
        if let Cover::Blame(b) = std::mem::replace(&mut self.cover, Cover::None) {
            before = b.before;
            if b.path == path || at.is_some() {
                before.push((b.at, b.path, b.list.at));
            }
        }
        self.set_view(View::Graph);
        self.focus = Focus::Main;
        self.cover = Cover::Blame(Box::new(BlameView { path: path.clone(), at: at.clone(), blame: Blame::default(), list: List { at: line.saturating_sub(1) as usize, top: 0, high: self.main.high }, loading: true, span: (0, 0), before }));
        self.later(move |r| {
            let answer = r.blame(&path, at.as_deref());
            Msg::Blame { path, at, answer }
        });
    }
    pub fn set_scope(&mut self, scope: Scope) {
        self.set_view(View::Graph);
        self.cover = Cover::None;
        self.scope = scope;
        self.main = List { high: self.main.high, ..Default::default() };
        self.shown.title = None;
        self.go_to = None;
        self.load_history();
        self.focus = Focus::Main;
    }
    pub fn set_view(&mut self, view: View) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.filter = None;
        self.filtering = false;
        self.alone = false;
        self.make_side();
        self.focus = if view == View::Changes { Focus::Side } else { Focus::Main };
        match view {
            View::Changes => self.show_change(false),
            View::Branches => self.read_versus(),
            View::Pulse if self.pulse.is_none() => self.later(|r| Msg::Pulse(Box::new(pulse::read(&r)))),
            _ => {}
        }
        self.keep_places();
    }
    fn keep_places(&mut self) {
        let (a, b, c) = (self.rows(), self.changes().len(), self.table_rows().len());
        self.main.at = self.main.at.min(a.saturating_sub(1));
        self.files.go(self.files.at, b);
        self.table.go(self.table.at, c);
        self.selected();
    }

    // ---- Doing ----
    pub fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), true, Instant::now() + Duration::from_secs(4)));
    }
    fn no(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), false, Instant::now() + Duration::from_secs(5)));
    }
    fn fail(&mut self, title: &str, error: &str) {
        self.popups.push(Popup::Text { title: title.into(), lines: error.lines().map(|l| l.replace('\t', "  ")).collect(), top: 0 });
    }
    pub fn act(&mut self, op: Op) {
        if !self.busy.is_empty() {
            return self.no(format!("One moment, still busy: {}", self.busy[0]));
        }
        self.busy.push(op.title.clone());
        self.later(move |r| {
            let outcome = ops::perform(&r, &op);
            Msg::Done { op: Box::new(op), outcome }
        });
    }
    fn done(&mut self, op: Op, out: Outcome) {
        self.busy.clear();
        self.log.extend(out.log);
        let len = self.log.len();
        self.log.drain(..len.saturating_sub(500));
        self.reading = (false, false);
        self.versus.clear();
        self.go_to = op.show.clone().map(|name| self.refs.local.iter().find(|b| b.name == name).map(|b| b.id.clone()).unwrap_or(name)).filter(|x| x.len() >= 40);
        self.refresh();
        self.show_change(true);
        tell_editor("checktime");
        match out.said {
            Ok(said) => {
                if op.kind == Kind::Ending {
                    self.undos.truncate(self.conflict.take().unwrap_or(0));
                }
                if let Some(u) = out.undo {
                    self.undos.push(u);
                }
                if op.title.starts_with("Commit") || op.title.starts_with("Amend") {
                    self.committed = std::mem::take(&mut self.message);
                    self.amend = false;
                    if self.focus == Focus::Text {
                        self.focus = Focus::Side;
                    }
                    let _ = std::fs::remove_file(self.repo.dir.join("GITTER_MSG"));
                }
                if (op.title.starts_with("Undo: Commit") || op.title.starts_with("Undo: Amend")) && self.message.is_empty() {
                    self.message = std::mem::take(&mut self.committed);
                }
                if op.title.starts_with("git ") && !said.is_empty() {
                    return self.fail(&op.title, &said);
                }
                if matches!(op.kind, Kind::Pull | Kind::Push { .. }) || op.title.starts_with("Fetch") || op.title.starts_with("Get") {
                    self.ask_server(true);
                }
                if !op.quiet {
                    let more = match op.kind {
                        Kind::Pull if said.contains("Already up to date") => ": nothing new",
                        Kind::Push { .. } if said.contains("Everything up-to-date") => ": nothing new",
                        _ => "",
                    };
                    self.say(format!("{} {}{more}", self.icons.check, past(&op.title)));
                }
            }
            Err(e) => self.explain(op, &e),
        }
    }

    /// What to do about an error, where gitter knows something.
    fn explain(&mut self, op: Op, e: &str) {
        let retry = |steps: Vec<Step>, title: &str, back: Back| Then::Op(Box::new(Op::new(title, steps).back(back)));
        if ops::wants_to_ask(e) {
            let args = op.steps.iter().rev().find_map(|s| if let Step::Git { args, .. } = s { Some(args.clone()) } else { None }).unwrap_or_default();
            let mut m = Menu::new("git wants to ask you something", vec![item("enter", "Run it in the terminal, where it can ask", format!("git {}", args.join(" ")), Then::Terminal(args))]);
            m.text = e.lines().take(6).map(String::from).collect();
            return self.popups.push(Popup::Menu(m));
        }
        if e.contains("CONFLICT") || e.contains("after resolving the conflicts") || e.contains("Resolve all conflicts") {
            self.conflict.get_or_insert(self.undos.len());
            self.set_view(View::Changes);
            self.focus = Focus::Side;
            self.files.at = 0;
            return self.no("Both sides changed the same lines. Choose for each file, then press ctrl+n to go on.");
        }
        match &op.kind {
            Kind::Push { branch } if e.contains("[rejected]") || e.contains("fetch first") || e.contains("non-fast-forward") => {
                let mut force = vec!["push".to_string(), "--force-with-lease".into()];
                if let Some(b) = branch {
                    force.extend([self.remote_of(b), format!("{b}:{b}")]);
                }
                let mut m = Menu::new("The server has commits that you don't have", vec![
                    item("p", "Pull first, then push again", "", retry(vec![pull_step(&[]), git(["push"])], "Pull and push", Back::None)),
                    item("f", "Replace them with yours", "force, but not if somebody pushed since your last fetch", retry(vec![git(force)], "Force push", Back::None)),
                ]);
                m.items[1].danger = true;
                self.popups.push(Popup::Menu(m));
            }
            Kind::Pull if e.contains("divergent") || e.contains("Not possible to fast-forward") => {
                self.popups.push(Popup::Menu(Menu::new("You and the server both have new commits", vec![
                    item("r", "Put yours after theirs", "rebase: a straight line", retry(vec![pull_step(&["--rebase"])], "Pull and rebase", Back::Keep)),
                    item("m", "Join them with a merge commit", "merge", retry(vec![pull_step(&["--no-rebase"])], "Pull and merge", Back::Keep)),
                ])));
            }
            Kind::Pull if e.contains("no tracking information") => {
                self.command(Cmd::Upstream);
            }
            Kind::Switch { steps } if e.contains("would be overwritten") => {
                let mut all = vec![git(["stash", "push", "--include-untracked", "-m", "gitter: before switching"])];
                all.extend(op.steps[steps.saturating_sub(1).min(op.steps.len() - 1)..].iter().cloned());
                let stay = all.clone();
                all.push(git(["stash", "pop"]));
                self.popups.push(Popup::Menu(Menu::new("Your changes are in the way", vec![
                    item("b", "Bring them along", "stash, switch, put them back", retry(all, "Switch with changes", Back::Switch)),
                    item("s", "Leave them in a stash", "", retry(stay, "Switch, changes are in a stash", Back::Switch)),
                    item("c", "Commit them first", "", Then::Cmd(Cmd::Commit)),
                ])));
            }
            _ => self.fail(&format!("{} did not work", op.title), e),
        }
    }

    fn remote_of(&self, branch: &str) -> String {
        let up = self.refs.local.iter().find(|b| b.name == branch).and_then(|b| b.upstream.clone());
        up.and_then(|u| self.refs.remotes.iter().find(|r| u.starts_with(&format!("{r}/"))).cloned()).or_else(|| self.refs.remotes.iter().find(|r| *r == "origin").cloned()).or_else(|| self.refs.remotes.first().cloned()).unwrap_or_else(|| "origin".into())
    }

    /// Download one branch. Also works in a clone that was made for a single branch:
    /// there, git first has to be told that this branch exists.
    fn get_steps(&self, b: &Branch) -> Vec<Step> {
        let remote = b.remote.clone().unwrap_or_default();
        let mut steps = vec![];
        if !self.repo.fetches(&remote, &b.name) {
            steps.push(git(["remote", "set-branches", "--add", &remote, &b.name]));
        }
        if !b.here || b.stale {
            let mut args = s(&["fetch"]);
            if self.refs.shallow {
                let deep: u32 = self.repo.read(&["rev-list", "--count", "HEAD"]).ok().and_then(|n| n.trim().parse().ok()).unwrap_or(0);
                args.push(format!("--depth={}", deep.max(50)));
            }
            args.extend([remote.clone(), format!("+refs/heads/{0}:refs/remotes/{remote}/{0}", b.name)]);
            steps.push(git(args));
        }
        steps
    }
    /// The command line uses this as well.
    pub fn get(&self, b: &Branch, switch: bool) -> Op {
        let mut steps = self.get_steps(b);
        let local = self.refs.local.iter().find(|l| l.name == b.name);
        let own = local.is_some_and(|l| l.upstream.as_deref() == Some(&b.refname()));
        // Another remote may have a branch of the same name
        let name = if local.is_some() && !own { format!("{}-{}", b.remote.clone().unwrap_or_default(), b.name) } else { b.name.clone() };
        steps.push(match (local.is_some() && own, switch) {
            (true, true) => git(["switch", &name]),
            (true, false) => git(["branch", "--set-upstream-to", &b.refname(), &name]),
            (false, true) => git(["switch", "-c", &name, "--track", &b.refname()]),
            (false, false) => git(["branch", "--track", &name, &b.refname()]),
        });
        let undo = if local.is_some() && own { vec![] } else { vec![git(["branch", "-D", &name])] };
        let count = steps.len();
        Op::new(format!("Get {name}"), steps).back(if switch { Back::Switch } else { Back::None }).undo(undo).kind(Kind::Switch { steps: count })
    }

    pub fn commit(&mut self) {
        if self.message.is_empty() && !self.amend {
            self.focus = Focus::Text;
            return self.no("Write what you did first");
        }
        if self.status.conflicts() > 0 {
            return self.no("There are conflicts left to resolve");
        }
        let text = self.message.text();
        let all = self.status.staged.is_empty() && !self.amend && self.refs.doing.is_none();
        if all && self.status.work.is_empty() {
            return self.no("Nothing has changed");
        }
        let mut args = s(&["commit", "-F", "-"]);
        if self.amend {
            args.push("--amend".into());
        }
        let mut steps = vec![git(args).input(text)];
        let title = if self.amend { "Amend" } else { "Commit" };
        if all {
            steps.insert(0, git(["add", "--all"]));
            let n = self.status.total();
            let op = Op::new(format!("Commit all {n} file{}", if n == 1 { "" } else { "s" }), steps).back(Back::Soft);
            return self.ask("Nothing is staged", vec![format!("Commit all {n} changed file{}?", if n == 1 { "" } else { "s" })], &format!("Commit all {n}"), Then::Op(Box::new(op)), false);
        }
        let op = match &self.refs.doing {
            Some(doing) => Op::new(title, steps).back(self.start_of(doing)).kind(Kind::Ending),
            None => Op::new(title, steps).back(Back::Soft),
        };
        self.act(op);
    }
    /// Where the branch was before the merge or rebase that is going on.
    fn start_of(&self, doing: &str) -> Back {
        let file = match doing {
            "rebase" => ["rebase-merge/orig-head", "rebase-apply/orig-head"].as_slice(),
            _ => &["sequencer/head"],
        };
        file.iter().find_map(|f| std::fs::read_to_string(self.repo.dir.join(f)).ok()).map(|id| Back::To(id.trim().to_string())).unwrap_or(Back::Keep)
    }

    fn ask(&mut self, title: &str, text: Vec<String>, yes: &str, then: Then, danger: bool) {
        let mut m = Menu::new(title, vec![item("y", yes, "", then), item("n", "No", "", Then::Nothing)]);
        m.items[0].danger = danger;
        m.text = text;
        self.popups.push(Popup::Menu(m));
    }
    fn typed(&mut self, what: What, title: &str, hint: &str, text: &str) {
        self.popups.push(Popup::Input { title: title.into(), hint: hint.into(), area: Area::new(text), what });
    }
    pub fn then(&mut self, then: Then) {
        match then {
            Then::Nothing => {}
            Then::Cmd(c) => self.command(c),
            Then::Op(op) => self.act(*op),
            Then::Type(what, title, hint, text) => self.typed(what, &title, &hint, &text),
            Then::Terminal(args) => self.terminal = Some(args),
            Then::Scope(scope) => self.set_scope(scope),
        }
    }

    /// A field was filled in.
    pub fn entered(&mut self, what: What, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        // git allows no spaces in names, and people type them
        let name = text.replace(' ', "-");
        match what {
            What::NewBranch(at) => {
                let op = Op::new(format!("New branch {name}"), vec![git(["switch", "-c", &name, "--no-track", &at])]).back(Back::Switch).undo(vec![git(["branch", "-D", &name])]).kind(Kind::Switch { steps: 1 });
                self.act(op);
            }
            What::Rename(old) => self.act(Op::new(format!("Rename {old} to {name}"), vec![git(["branch", "-m", &old, &name])]).undo(vec![git(["branch", "-m", &name, &old])])),
            What::Tag(at) => self.act(Op::new(format!("Tag {name}"), vec![git(["tag", &name, &at])]).undo(vec![git(["tag", "-d", &name])])),
            What::StashAll(more) => {
                let mut args = s(&["stash", "push", "-m", &text]);
                args.extend(more);
                self.act(Op::new("Put changes aside", vec![git(args)]).undo(vec![git(["stash", "pop", "--index"])]));
            }
            What::Git => {
                let args = words(text.strip_prefix("git ").unwrap_or(&text));
                self.act(Op::new(format!("git {}", args.join(" ")), vec![git(args)]).back(Back::Keep));
            }
            What::Reword(id) => self.reword(&id, &text),
            What::Search => self.search(&text),
            What::Worktree(branch, remote) => {
                let mut args = s(&["worktree", "add"]);
                if remote {
                    let short = branch.split_once('/').map(|x| x.1).unwrap_or(&branch);
                    args.extend(s(&["--track", "-b", short, &text, &branch]));
                } else {
                    args.extend([text.clone(), branch]);
                }
                self.act(Op::new(format!("Open in {text}"), vec![git(args)]).undo(vec![git(["worktree", "remove", &text])]));
            }
            What::RebaseWord(i) => {
                if let Some(Popup::Plan(p)) = self.popups.last_mut() {
                    if let Some(x) = p.items.get_mut(i) {
                        x.2 = Some(text);
                    }
                }
            }
        }
    }
    pub fn search(&mut self, text: &str) {
        if text.len() >= 4 && text.len() <= 40 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            if let Ok(id) = self.repo.read(&["rev-parse", "--verify", "-q", &format!("{text}^{{commit}}")]) {
                return self.go_commit(id.trim().to_string());
            }
        }
        self.set_scope(Scope::Search(text.to_string()));
    }
    fn go_commit(&mut self, id: String) {
        self.set_view(View::Graph);
        self.cover = Cover::None;
        self.shown.title = None;
        self.focus = Focus::Main;
        if self.scope != Scope::All {
            self.scope = Scope::All;
            self.go_to = Some(id);
            return self.load_history();
        }
        match self.hist.find(&id) {
            Some(i) => {
                let len = self.rows();
                self.main.go(i + usize::from(self.wip()), len);
                self.selected();
            }
            None => {
                self.go_to = Some(id);
                self.hist.more();
            }
        }
    }

    // ---- Rebases ----
    fn editor_env(&self, todo: &str) -> Result<(Step, String), String> {
        let dir = self.repo.dir.join("gitter");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join("plan");
        std::fs::write(&file, todo).map_err(|e| e.to_string())?;
        let path = file.to_string_lossy().replace('\'', "'\\''");
        Ok((git(Vec::<String>::new()), format!("cp '{path}'")))
    }
    fn rebase_op(&self, title: &str, base: &str, todo: &str) -> Result<Op, String> {
        let (_, editor) = self.editor_env(todo)?;
        let mut args = s(&["-c", "rebase.autoStash=true", "-c", "rebase.updateRefs=false", "rebase", "-i", "--empty=drop"]);
        args.push(if base.is_empty() { "--root".into() } else { base.to_string() });
        Ok(Op::new(title, vec![git(args).env("GIT_SEQUENCE_EDITOR", editor).env("GIT_EDITOR", "true")]).back(Back::Keep))
    }
    /// The commits from HEAD down to this one, oldest first, or why it is not possible.
    fn line_to(&self, id: &str) -> Result<(String, Vec<Commit>), String> {
        if self.repo.read(&["merge-base", "--is-ancestor", id, "HEAD"]).is_err() {
            return Err("That commit is not part of the current branch".into());
        }
        let base = self.repo.read(&["rev-parse", "--verify", "-q", &format!("{id}^")]).unwrap_or_default().trim().to_string();
        let range = if base.is_empty() { "HEAD".to_string() } else { format!("{base}..HEAD") };
        let out = self.repo.read(&["log", "--reverse", "--topo-order", "--format=%H%x1f%P%x1f%an%x1f%ct%x1f%s", &range])?;
        let list: Vec<Commit> = out
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.splitn(5, '\u{1f}').collect();
                (f.len() == 5).then(|| Commit { id: f[0].into(), parents: f[1].split_whitespace().map(Into::into).collect(), author: f[2].into(), time: f[3].parse().unwrap_or(0), subject: f[4].into() })
            })
            .collect();
        if list.iter().any(|c| c.parents.len() > 1) {
            return Err("There is a merge in between, and rearranging would lose it".into());
        }
        if list.len() > 300 {
            return Err(format!("{} commits are too many to rearrange at once", list.len()));
        }
        Ok((base, list))
    }
    fn pushed(&self, id: &str) -> bool {
        let out = self.repo.read(&["branch", "-r", "--contains", id, "--format=%(refname)"]).unwrap_or_default();
        !out.trim().is_empty()
    }
    fn reword(&mut self, id: &str, text: &str) {
        if self.refs.head == id {
            return self.act(Op::new("Change the message", vec![git(["commit", "--amend", "--only", "--allow-empty", "-F", "-"]).input(text)]).back(Back::Soft));
        }
        let made = self.line_to(id).and_then(|(base, list)| {
            let plan = Plan { base, items: list.into_iter().map(|c| (Do::Pick, c.clone(), (&*c.id == id).then(|| text.to_string()))).collect(), list: List::default() };
            self.plan_op("Change the message", &plan)
        });
        match made {
            Ok(op) => self.act(op),
            Err(e) => self.no(e),
        }
    }
    fn plan_op(&self, title: &str, p: &Plan) -> Result<Op, String> {
        let mut todo = String::new();
        let first = p.items.iter().find(|x| x.0 != Do::Drop).ok_or("Then nothing would be left")?;
        if first.0 != Do::Pick {
            return Err("The oldest commit has nothing below it to join".into());
        }
        let dir = self.repo.dir.join("gitter");
        for (i, (what, c, text)) in p.items.iter().enumerate() {
            let word = match what {
                Do::Pick => "pick",
                Do::Squash => "squash",
                Do::Fixup => "fixup",
                Do::Drop => "drop",
            };
            todo += &format!("{word} {}\n", c.id);
            if let (Some(text), true) = (text, *what != Do::Drop) {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let file = dir.join(format!("message-{i}"));
                std::fs::write(&file, text).map_err(|e| e.to_string())?;
                todo += &format!("exec git commit --amend --allow-empty --no-verify -q -F '{}'\n", file.to_string_lossy().replace('\'', "'\\''"));
            }
        }
        self.rebase_op(title, &p.base, &todo)
    }
    pub fn run_plan(&mut self, p: Plan) {
        match self.plan_op("Rearrange commits", &p) {
            Ok(op) => self.act(op),
            Err(e) => {
                self.popups.push(Popup::Plan(p));
                self.no(e);
            }
        }
    }

    // ---- Commands ----
    pub fn command(&mut self, cmd: Cmd) {
        let ctx = self.ctx();
        let branch = self.side_branch().cloned().filter(|_| matches!(ctx, Some(Ctx::Local | Ctx::Remote)));
        let side = if self.view == View::Graph && self.focus == Focus::Side { self.side_rows.get(self.side.at).cloned() } else { None };
        let commit = if ctx == Some(Ctx::Commit) { self.selected_commit() } else { None };
        // What most commands need: something git can find, and what to call it
        let target: Option<(String, String)> = match (&branch, &side, &commit) {
            (Some(b), ..) => Some((b.refname(), b.refname())),
            (_, Some(Side::Tag(i)), _) => self.refs.tags.get(*i).map(|t| (t.name.clone(), t.name.clone())),
            (_, Some(Side::Stash(i)), _) => self.refs.stashes.get(*i).map(|t| (t.id.clone(), t.name.clone())),
            (_, _, Some(c)) => Some((c.id.to_string(), c.id[..7].to_string())),
            _ => None,
        };
        // A branch that only the server knows has to come here first
        let away = branch.as_ref().is_some_and(|b| !b.here);
        if away && matches!(cmd, Cmd::Enter | Cmd::Merge | Cmd::Rebase | Cmd::Compare | Cmd::NewBranch | Cmd::Only | Cmd::Reset | Cmd::Worktree) {
            let b = branch.unwrap();
            let steps = self.get_steps(&b);
            return self.act(Op::new(format!("Get {}", b.refname()), steps).show(b.id.clone()));
        }
        match cmd {
            Cmd::Quit => self.quit = true,
            Cmd::Help => self.help(),
            Cmd::Menu => self.menu(None),
            Cmd::ViewGraph => {
                if self.view == View::Graph && !matches!(self.cover, Cover::None) {
                    self.cover = Cover::None;
                }
                self.set_view(View::Graph);
            }
            Cmd::ViewChanges => self.set_view(View::Changes),
            Cmd::ViewBranches => self.set_view(View::Branches),
            Cmd::ViewPulse => self.set_view(View::Pulse),
            Cmd::Next => self.next(1),
            Cmd::Previous => self.next(-1),
            Cmd::Bigger => self.alone = !self.alone,
            Cmd::Find => {
                if self.view == View::Branches || (self.view == View::Graph && self.focus == Focus::Side) {
                    self.filter.get_or_insert_default();
                    self.filtering = true;
                } else {
                    self.typed(What::Search, "Search all commits", "words of a message   @author   file:name   code:text   or an id", "");
                }
            }
            Cmd::Fetch => {
                self.ask_server(true);
                self.act(Op::new("Fetch", vec![git(["fetch", "--all", "--prune"])]));
            }
            Cmd::Pull => self.act(Op::new("Pull", vec![pull_step(&[])]).back(Back::Keep).kind(Kind::Pull)),
            Cmd::Push => {
                let b = self.refs.branch.clone();
                if b.is_empty() {
                    return self.no("You are not on a branch");
                }
                let up = self.refs.local.iter().find(|x| x.head).is_some_and(|x| x.upstream.is_some() && !x.gone);
                let step = if up { git(["push"]) } else { git(["push", "-u", &self.remote_of(&b), &b]) };
                self.act(Op::new("Push", vec![step]).kind(Kind::Push { branch: None }));
            }
            Cmd::Commit => {
                self.set_view(View::Changes);
                self.focus = Focus::Text;
            }
            Cmd::Undo => self.undo(),
            Cmd::Refresh => {
                self.loaded.0.clear();
                self.pulse = None;
                self.refresh();
                self.ask_server(true);
                self.say("Looked again");
            }
            Cmd::Log => {
                let lines = if self.log.is_empty() { vec!["Nothing yet".into()] } else { self.log.clone() };
                let top = lines.len().saturating_sub(20);
                self.popups.push(Popup::Text { title: "What gitter told git".into(), lines, top });
            }
            Cmd::Git => self.typed(What::Git, "git", "any command, for example: log -3", ""),
            Cmd::Web => self.web(ctx, commit.as_ref()),
            Cmd::Enter => self.enter(ctx, side, branch),
            Cmd::Switch => match (ctx, side, branch) {
                (Some(Ctx::Remote), _, Some(b)) => {
                    let op = self.get(&b, true);
                    self.act(op);
                }
                (Some(Ctx::Local), _, Some(b)) => {
                    if !b.head {
                        self.act(Op::new(format!("Switch to {}", b.name), vec![git(["switch", &b.name])]).back(Back::Switch).kind(Kind::Switch { steps: 1 }));
                    }
                }
                (_, Some(Side::Pull(i)), _) => {
                    let Some(p) = self.pulls.get(i).cloned() else { return };
                    // GitHub keeps every pull request under this name, also from other people's copies
                    let remote = self.remote_of("");
                    let name = if self.refs.local.iter().any(|b| b.name == p.branch) { format!("pr-{}", p.number) } else { p.branch.clone() };
                    self.act(Op::new(format!("Check out #{}", p.number), vec![git(["fetch", &remote, &format!("+refs/pull/{}/head:refs/heads/{name}", p.number)]), git(["switch", &name])]).back(Back::Switch).kind(Kind::Switch { steps: 2 }));
                }
                (Some(Ctx::Commit), ..) => {
                    let c = commit.unwrap();
                    // On a branch is better than on no branch
                    let here: Vec<Item> = self.refs.local.iter().filter(|b| b.id == *c.id && !b.head).map(|b| item("", format!("Switch to {}", b.name), "", Then::Op(Box::new(Op::new(format!("Switch to {}", b.name), vec![git(["switch", &b.name])]).back(Back::Switch).kind(Kind::Switch { steps: 1 }))))).collect();
                    let look = Then::Op(Box::new(Op::new(format!("Go to {}", &c.id[..7]), vec![git(["switch", "--detach", &c.id])]).back(Back::Switch).kind(Kind::Switch { steps: 1 })));
                    let mut items = here;
                    items.push(item("n", "Start a branch here", "", Then::Cmd(Cmd::NewBranch)));
                    items.push(item("l", "Only look around", "on no branch, z brings you back", look));
                    self.popups.push(Popup::Menu(Menu::new(format!("Go to {}", &c.id[..7]), items)));
                }
                _ => {}
            },
            Cmd::Get => {
                if let Some(b) = branch {
                    let op = self.get(&b, false);
                    self.act(op);
                }
            }
            Cmd::GetAll => {
                if let Some(r) = branch.and_then(|b| b.remote) {
                    self.ask(&format!("Every branch of {r}"), vec![format!("Changes this clone so that each fetch brings all branches of {r}, and gets them now.")], "Get them all", Then::Op(Box::new(Op::new(format!("Get every branch of {r}"), vec![git(["remote", "set-branches", &r, "*"]), git(["fetch", &r])]))), false);
                }
            }
            Cmd::NewBranch => {
                if let Some((at, name)) = target {
                    self.typed(What::NewBranch(at), &format!("New branch from {name}"), "its name", "");
                }
            }
            Cmd::Rename => {
                if let Some(b) = branch {
                    self.typed(What::Rename(b.name.clone()), "Rename the branch", "", &b.name);
                }
            }
            Cmd::Delete => self.delete(side, branch),
            Cmd::Merge => {
                if let Some((t, name)) = target {
                    let on = self.refs.branch.clone();
                    let op = |title: &str, args: &[&str]| Then::Op(Box::new(Op::new(format!("{title} {name}"), vec![git(["-c", "merge.autoStash=true", "merge"].iter().chain(args).copied().chain([t.as_str()]))]).back(Back::Keep)));
                    let items = vec![item("m", "Merge", "a merge commit only if it is needed", op("Merge", &["--no-edit"])), item("n", "Merge, always with a merge commit", "", op("Merge", &["--no-ff", "--no-edit"])), item("s", "Everything as one change to commit (squash)", "", op("Squash", &["--squash"]))];
                    self.popups.push(Popup::Menu(Menu::new(format!("{name} into {on}"), items)));
                }
            }
            Cmd::Rebase => {
                if let Some((t, name)) = target {
                    let on = self.refs.branch.clone();
                    let mut text = vec![format!("Puts the commits of {on} after {name}.")];
                    if self.pushed("HEAD") {
                        text.push(format!("{on} is on the server already: others who use it will notice."));
                    }
                    self.ask(&format!("Rebase {on} onto {name}"), text, "Rebase", Then::Op(Box::new(Op::new(format!("Rebase onto {name}"), vec![git(["-c", "rebase.autoStash=true", "rebase", &t])]).back(Back::Keep))), false);
                }
            }
            Cmd::Compare => {
                if let Some((t, name)) = target {
                    if branch.as_ref().is_some_and(|b| b.head) {
                        // The current branch with itself says nothing: take the default branch
                        let trunk = self.refs.trunk();
                        self.compare(trunk.clone(), t, format!("{name} since {trunk}"));
                    } else {
                        let on = if self.refs.branch.is_empty() { "HEAD".into() } else { self.refs.branch.clone() };
                        self.compare("HEAD".into(), t, format!("{name} since {on}"));
                    }
                }
            }
            Cmd::Forward => {
                if let Some(b) = branch {
                    match b.upstream.as_ref().and_then(|u| self.refs.remotes.iter().find(|r| u.starts_with(&format!("{r}/"))).map(|r| (r.clone(), u[r.len() + 1..].to_string()))) {
                        _ if b.head => self.command(Cmd::Pull),
                        Some((r, up)) => self.act(Op::new(format!("Bring {} up to date", b.name), vec![git(["fetch", &r, &format!("{up}:{}", b.name)])]).undo(vec![git(["branch", "-f", &b.name, &b.id])])),
                        None => self.no("It follows no branch on a server"),
                    }
                }
            }
            Cmd::PushBranch => {
                if let Some(b) = branch {
                    let remote = self.remote_of(&b.name);
                    self.act(Op::new(format!("Push {}", b.name), vec![git(["push", "-u", &remote, &b.name])]).kind(Kind::Push { branch: Some(b.name) }));
                } else if let Some((_, tag)) = target {
                    self.act(Op::new(format!("Push {tag}"), vec![git(["push", &self.remote_of(""), &format!("refs/tags/{tag}")])]));
                }
            }
            Cmd::Upstream => {
                let b = branch.filter(|b| b.remote.is_none()).map(|b| b.name).unwrap_or(self.refs.branch.clone());
                let items = self.refs.remote.iter().filter(|r| r.here).map(|r| item("", r.refname(), "", Then::Op(Box::new(Op::new(format!("{b} follows {}", r.refname()), vec![git(["branch", "--set-upstream-to", &r.refname(), &b])]))))).collect::<Vec<_>>();
                if items.is_empty() {
                    return self.no("There is no branch on a server to follow");
                }
                let mut m = Menu::new(format!("Which branch does {b} follow?"), items);
                m.search = Some(Area::new(&b));
                if m.found().is_empty() {
                    m.search = Some(Area::default());
                }
                self.popups.push(Popup::Menu(m));
            }
            Cmd::PullRequest => {
                if let Some(Side::Pull(i)) = side {
                    if let Some(p) = self.pulls.get(i) {
                        open_web(&p.url);
                    }
                } else if let Some(b) = branch {
                    if let Some(p) = self.pulls.iter().find(|p| p.branch == b.name) {
                        return open_web(&p.url);
                    }
                    let Some(web) = self.repo.web(&b.remote.clone().unwrap_or_else(|| self.remote_of(&b.name))) else { return self.no("There is no web page for this remote") };
                    if b.remote.is_none() && b.upstream.is_none() {
                        return self.no("Push it first (u)");
                    }
                    let name = b.upstream.as_ref().and_then(|u| u.split_once('/')).map(|x| x.1.to_string()).unwrap_or(b.name.clone());
                    open_web(&if name == self.refs.default {
                        web
                    } else if web.contains("gitlab") {
                        format!("{web}/-/merge_requests/new?merge_request[source_branch]={name}")
                    } else {
                        format!("{web}/compare/{}...{name}?expand=1", self.refs.default)
                    });
                }
            }
            Cmd::Worktree => {
                if let Some(b) = branch {
                    let folder = self.repo.root.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    self.typed(What::Worktree(b.refname(), b.remote.is_some()), &format!("Open {} in a folder of its own", b.name), "the folder", &format!("../{folder}-{}", b.name.replace('/', "-")));
                }
            }
            Cmd::Clean => self.clean(),
            Cmd::Copy => {
                let text = match (ctx, &side) {
                    (Some(Ctx::Commit), _) => commit.map(|c| c.id.to_string()),
                    (Some(Ctx::Blame), _) => Some(self.shown.to.clone()),
                    (_, Some(Side::Pull(i))) => self.pulls.get(*i).map(|p| p.branch.clone()),
                    (_, Some(Side::Tree(i))) => self.refs.worktrees.get(*i).map(|p| p.path.clone()),
                    _ => self.path().map(|p| p.0).or(target.map(|t| t.1)),
                };
                if let Some(t) = text {
                    copy(&t);
                    self.say(format!("Copied {t}"));
                }
            }
            Cmd::Only => {
                let to = if self.scope == Scope::All { target.map(|t| Scope::One(t.0)) } else { Some(Scope::All) };
                if let Some(scope) = to {
                    self.set_scope(scope);
                }
            }
            Cmd::Tag => {
                if let Some((at, name)) = target {
                    self.typed(What::Tag(at), &format!("Tag {name}"), "for example v1.2.0", "");
                }
            }
            Cmd::Pick => {
                if let Some(c) = commit {
                    let mut args = s(&["cherry-pick"]);
                    if c.parents.len() > 1 {
                        args.extend(s(&["-m", "1"]));
                    }
                    args.push(c.id.to_string());
                    self.act(Op::new(format!("Copy {} here", &c.id[..7]), vec![git(args)]).back(Back::Keep));
                }
            }
            Cmd::Revert => {
                if let Some(c) = commit {
                    let mut args = s(&["revert", "--no-edit"]);
                    if c.parents.len() > 1 {
                        args.extend(s(&["-m", "1"]));
                    }
                    args.push(c.id.to_string());
                    self.ask(&format!("Undo {} with a new commit?", &c.id[..7]), vec![c.subject.to_string()], "Revert", Then::Op(Box::new(Op::new(format!("Revert {}", &c.id[..7]), vec![git(args)]).back(Back::Keep))), false);
                }
            }
            Cmd::Reset => {
                if let Some((t, name)) = target {
                    let on = if self.refs.branch.is_empty() { "HEAD".into() } else { self.refs.branch.clone() };
                    let mut hard = Op::new(format!("Reset to {name}"), vec![git(["reset", "--hard", &t])]).back(Back::Keep);
                    hard.save_all = true;
                    let op = |mode: &str, back| Then::Op(Box::new(Op::new(format!("Reset to {name}"), vec![git(["reset", mode, &t])]).back(back)));
                    let mut m = Menu::new(format!("Move {on} to {name}"), vec![item("s", "Keep the changes, staged", "soft", op("--soft", Back::Soft)), item("m", "Keep the changes, not staged", "mixed", op("--mixed", Back::Soft)), item("h", "Throw the changes away", "hard, z brings them back", Then::Op(Box::new(hard)))]);
                    m.items[2].danger = true;
                    self.popups.push(Popup::Menu(m));
                }
            }
            Cmd::Interactive => {
                if let Some(c) = commit {
                    match self.line_to(&c.id) {
                        Ok((base, list)) => {
                            let at = list.len().saturating_sub(1);
                            if self.pushed(&c.id) {
                                self.no("These commits are on the server already: others who have them will notice");
                            }
                            self.popups.push(Popup::Plan(Plan { base, items: list.into_iter().map(|c| (Do::Pick, c, None)).collect(), list: List { at, ..Default::default() } }));
                        }
                        Err(e) => self.no(e),
                    }
                }
            }
            Cmd::Reword => {
                if let Some(c) = commit {
                    let text = self.repo.read(&["show", "-s", "--format=%B", &c.id]).unwrap_or_default();
                    self.typed(What::Reword(c.id.to_string()), "Change the message", "alt+enter for a new line", text.trim_end());
                }
            }
            Cmd::Fixup => {
                if let Some(c) = commit {
                    if self.status.staged.is_empty() {
                        return self.no("Stage the changes first that belong into it");
                    }
                    if let Err(e) = self.line_to(&c.id) {
                        return self.no(e);
                    }
                    let onto = c.parents.first().map(|p| p.to_string()).unwrap_or_else(|| "--root".into());
                    let rebase = git(["-c", "rebase.autoStash=true", "rebase", "-i", "--autosquash", &onto]).env("GIT_SEQUENCE_EDITOR", "true").env("GIT_EDITOR", "true");
                    self.act(Op::new(format!("Put the changes into {}", &c.id[..7]), vec![git(["commit", "--no-verify", &format!("--fixup={}", c.id)]), rebase]).back(Back::Keep));
                }
            }
            Cmd::Apply | Cmd::Pop => {
                if let Some(Side::Stash(i)) = side {
                    if let Some(x) = self.refs.stashes.get(i).cloned() {
                        let pop = cmd == Cmd::Pop;
                        let undo = if pop { vec![git(["stash", "store", "-m", &x.text, &x.id])] } else { vec![] };
                        self.act(Op::new(if pop { "Apply and remove the stash" } else { "Apply the stash" }, vec![git(["stash", if pop { "pop" } else { "apply" }, &x.name])]).undo(undo));
                    }
                }
            }
            Cmd::Stage => self.stage(ctx),
            Cmd::StageAll => {
                let op = if self.status.work.is_empty() { Op::new("Unstage all", vec![self.unstage_step(&["."])]) } else { Op::new("Stage all", vec![git(["add", "--all"])]) };
                self.act(op.quiet());
            }
            Cmd::Discard => self.discard(ctx),
            Cmd::Edit => {
                if let Some((p, line)) = self.path() {
                    self.edit(&p, line);
                }
            }
            Cmd::History => {
                if let Some((p, _)) = self.path() {
                    self.set_scope(Scope::File(p));
                }
            }
            Cmd::BlameFile => {
                if let Some((p, line)) = self.path() {
                    let at = matches!(ctx, Some(Ctx::CommitFile | Ctx::ReadDiff)).then(|| self.shown.to.clone()).filter(|t| !t.is_empty());
                    self.open_blame(p, at, line);
                }
            }
            Cmd::Older => {
                if let Cover::Blame(b) = &self.cover {
                    if let Some(l) = b.blame.lines.get(b.list.at) {
                        match b.blame.commits[l.commit].previous.clone() {
                            Some((id, path)) => {
                                let line = b.list.at as u32 + 1;
                                self.open_blame(path, Some(id), line);
                            }
                            None => self.no("That commit made the file: there is nothing before it"),
                        }
                    }
                }
            }
            Cmd::Ignore => {
                if let Some(c) = self.file().cloned() {
                    let mut items = vec![item("f", format!("This file: /{}", c.path), "", self.ignore(&format!("/{}", c.path)))];
                    if let Some((dir, _)) = c.path.rsplit_once('/') {
                        items.push(item("d", format!("Its folder: /{dir}/"), "", self.ignore(&format!("/{dir}/"))));
                    }
                    if let Some((_, ext)) = c.path.rsplit('/').next().unwrap_or("").rsplit_once('.') {
                        items.push(item("e", format!("Every *.{ext}"), "", self.ignore(&format!("*.{ext}"))));
                    }
                    self.popups.push(Popup::Menu(Menu::new("Never show", items)));
                }
            }
            Cmd::Stash => {
                let ask = |what: &str, more: &[&str]| Then::Type(What::StashAll(s(more)), what.into(), "a name for it".into(), "changes".into());
                let mut items = vec![item("a", "All changes", "with new files", ask("Put all changes aside", &["--include-untracked"])), item("s", "Only staged changes", "", ask("Put staged changes aside", &["--staged"])), item("k", "Only what is not staged", "", ask("Put aside what is not staged", &["--keep-index", "--include-untracked"]))];
                if let Some(c) = self.file().filter(|_| ctx == Some(Ctx::Change)) {
                    items.push(item("f", "Only this file", c.path.clone(), ask("Put this file aside", &["--include-untracked", "--", &c.path])));
                }
                self.popups.push(Popup::Menu(Menu::new("Put changes aside", items)));
            }
            Cmd::Amend => {
                self.set_view(View::Changes);
                self.amend = !self.amend;
                if self.amend {
                    let text = self.repo.read(&["show", "-s", "--format=%B", "HEAD"]).unwrap_or_default();
                    self.message = Area::new(text.trim_end());
                } else {
                    self.message = Area::default();
                }
                self.focus = Focus::Text;
            }
            Cmd::Editor => self.terminal = Some(if self.amend { s(&["commit", "--amend"]) } else { s(&["commit"]) }),
            Cmd::Ours | Cmd::Theirs => {
                if let Some(c) = self.file().cloned() {
                    if !c.conflict {
                        return self.no("This file has no conflict");
                    }
                    let side = if cmd == Cmd::Ours { "--ours" } else { "--theirs" };
                    self.act(Op::new(format!("Take {} for {}", &side[2..], c.path), vec![git(["checkout", side, "--", &c.path]), git(["add", "--", &c.path])]).save(vec![c.path]));
                }
            }
            Cmd::Continue | Cmd::Abort | Cmd::Skip => {
                let Some(doing) = self.refs.doing.clone() else { return self.no("There is no merge or rebase to go on with") };
                let (word, title) = match cmd {
                    Cmd::Continue => ("--continue", format!("Go on with the {doing}")),
                    Cmd::Skip => ("--skip", "Leave this commit out".to_string()),
                    _ => ("--abort", format!("Give up the {doing}")),
                };
                if doing == "bisect" {
                    return self.act(Op::new("End the bisect", vec![git(["bisect", "reset"])]));
                }
                if cmd == Cmd::Continue && self.status.conflicts() > 0 {
                    return self.no("There are conflicts left to resolve");
                }
                let op = Op::new(title.clone(), vec![git([doing.as_str(), word]).env("GIT_EDITOR", "true")]).kind(Kind::Ending);
                if cmd == Cmd::Abort {
                    return self.ask(&format!("{title}?"), vec!["Everything goes back to how it was before.".into()], "Give up", Then::Op(Box::new(op)), true);
                }
                self.act(op.back(self.start_of(&doing)));
            }
            Cmd::Mark => {
                if let Some(d) = &mut self.diff {
                    d.mark = if d.mark.is_some() { None } else { Some(d.list.at) };
                }
            }
            Cmd::NextHunk | Cmd::PreviousHunk => {
                if let Some(d) = self.current_diff() {
                    let at = d.list.at;
                    let to = if cmd == Cmd::NextHunk { d.diff.hunks.iter().find(|h| h.0 > at) } else { d.diff.hunks.iter().rev().find(|h| h.0 < at) }.map(|h| h.0);
                    if let Some(to) = to {
                        let len = d.diff.lines.len();
                        d.list.go(to, len);
                        d.list.top = to.saturating_sub(1).min(len.saturating_sub(d.list.high));
                    }
                }
            }
            Cmd::Spaces | Cmd::More | Cmd::Less => {
                match cmd {
                    Cmd::Spaces => self.spaces = !self.spaces,
                    Cmd::More => self.context = (self.context + 3).min(60),
                    _ => self.context = self.context.saturating_sub(3),
                }
                if self.view == View::Changes {
                    self.show_change(true);
                } else if let Cover::Diff(_) = self.cover {
                    self.open_file();
                }
                if cmd == Cmd::Spaces {
                    self.say(if self.spaces { "Changes of spaces are hidden" } else { "Changes of spaces are shown" });
                }
            }
            Cmd::Restore => {
                if let (Some((p, _)), false) = (self.path(), self.shown.to.is_empty()) {
                    let to = self.shown.to.clone();
                    self.ask("Bring back the file as it was?", vec![format!("{p} as in {}", &to[..to.len().min(7)])], "Bring it back", Then::Op(Box::new(Op::new(format!("Bring back {p}"), vec![git(["restore", &format!("--source={to}"), "--", &p])]).save(vec![p]))), false);
                }
            }
        }
    }

    fn enter(&mut self, ctx: Option<Ctx>, side: Option<Side>, branch: Option<Branch>) {
        match (ctx, side) {
            (_, Some(Side::Head(key, ..))) => {
                if !self.shut.remove(&key) {
                    self.shut.insert(key);
                }
                self.make_side();
            }
            (Some(Ctx::Local | Ctx::Remote), _) => self.go_commit(branch.unwrap().id),
            (Some(Ctx::Tag), Some(Side::Tag(i))) => self.go_commit(self.refs.tags[i].id.clone()),
            (Some(Ctx::Stash), _) => {
                self.focus = Focus::Detail;
                self.open_file();
            }
            (Some(Ctx::Tree), Some(Side::Tree(i))) => {
                let name = self.refs.worktrees[i].branch.clone();
                if let Some(b) = self.refs.local.iter().find(|b| b.name == name) {
                    self.go_commit(b.id.clone());
                }
            }
            (Some(Ctx::Pull), Some(Side::Pull(i))) => {
                let p = self.pulls[i].clone();
                match self.refs.remote.iter().chain(&self.refs.local).find(|b| b.name == p.branch).cloned() {
                    Some(b) if b.here => self.go_commit(b.id),
                    Some(b) => {
                        let steps = self.get_steps(&b);
                        self.act(Op::new(format!("Get {}", b.refname()), steps).show(b.id));
                    }
                    None => open_web(&p.url),
                }
            }
            (Some(Ctx::Commit), _) => {
                self.focus = Focus::Detail;
                if self.scope_file().is_some() || self.narrow {
                    self.open_file();
                }
            }
            (Some(Ctx::Wip), _) => self.set_view(View::Changes),
            (Some(Ctx::CommitFile), _) => {
                self.open_file();
                self.focus = Focus::Main;
            }
            (Some(Ctx::Change), _) => {
                if self.narrow && self.embed.is_some() {
                    if let Some((p, _)) = self.path() {
                        if diff_in_editor(&self.repo.root.join(&p)) {
                            return;
                        }
                    }
                }
                self.focus = Focus::Main;
                self.show_change(false);
            }
            (Some(Ctx::Blame), _) => {
                let id = self.shown.to.clone();
                if id.starts_with("00000000") {
                    return self.set_view(View::Changes);
                }
                self.go_commit(id);
            }
            _ => {}
        }
    }
    fn scope_file(&self) -> Option<&String> {
        match &self.scope {
            Scope::File(p) => Some(p),
            _ => None,
        }
    }
    /// The shown commit has files now. In the history of one file, that file comes first.
    pub fn pick_file(&mut self) {
        if let (Some(p), Some(d)) = (self.scope_file().cloned(), &self.shown.detail) {
            if self.shown.list.at == 0 && self.shown.file == 0 {
                self.shown.file = d.files.iter().position(|f| f.path == p || f.old.as_ref() == Some(&p)).unwrap_or(0);
            }
        }
    }
    fn compare(&mut self, from: String, to: String, title: String) {
        self.set_view(View::Graph);
        self.cover = Cover::None;
        self.show(format!("compare {from} {to}"), Some(from), to, Some(title));
        self.focus = Focus::Detail;
    }

    pub fn edit(&mut self, path: &str, line: u32) {
        let full = self.repo.root.join(path);
        if !open_in_editor(&full, line) {
            self.editor = Some((full.to_string_lossy().to_string(), line));
        }
    }

    fn web(&mut self, ctx: Option<Ctx>, commit: Option<&Commit>) {
        let remote = self.remote_of(&self.refs.branch.clone());
        let Some(web) = self.repo.web(&remote) else { return self.no("There is no web page for this remote") };
        let part = if web.contains("gitlab") { "/-" } else { "" };
        open_web(&match ctx {
            Some(Ctx::Commit) => format!("{web}{part}/commit/{}", commit.unwrap().id),
            Some(Ctx::Blame) => format!("{web}{part}/commit/{}", self.shown.to),
            Some(Ctx::CommitFile) => match self.path() {
                Some((p, _)) => format!("{web}{part}/blob/{}/{p}", self.shown.to),
                None => web,
            },
            Some(Ctx::Tag) => match self.side_rows.get(self.side.at) {
                Some(Side::Tag(i)) => format!("{web}{part}/tree/{}", self.refs.tags[*i].name),
                _ => web,
            },
            _ => web,
        });
    }

    fn unstage_step(&self, paths: &[&str]) -> Step {
        // Before the first commit there is nothing to go back to
        let base: &[&str] = if self.refs.head.is_empty() { &["rm", "-r", "--cached", "-q", "--"] } else { &["restore", "--staged", "--"] };
        git(base.iter().chain(paths).copied())
    }
    fn stage(&mut self, ctx: Option<Ctx>) {
        if ctx == Some(Ctx::Change) {
            let Some(c) = self.file().cloned() else { return };
            let mut paths = vec![c.path.as_str()];
            paths.extend(c.old.as_deref());
            let op = if c.staged { Op::new(format!("Unstage {}", c.path), vec![self.unstage_step(&paths)]) } else { Op::new(format!("Stage {}", c.path), vec![git(["add", "--all", "--"].iter().chain(&paths).copied())]) };
            return self.act(op.quiet());
        }
        let Some(d) = &self.diff else { return };
        let staged = matches!(d.what, Diffed::Staged { .. });
        if matches!(d.what, Diffed::New { .. }) && d.mark.is_none() {
            return self.act(Op::new(format!("Stage {}", d.path), vec![git(["add", "--", &d.path])]).quiet());
        }
        if matches!(d.what, Diffed::Work { conflict: true, .. }) {
            return self.no("Resolve the conflict first");
        }
        let (from, to) = d.chosen();
        let mut steps = vec![];
        if let Diffed::New { path } = &d.what {
            steps.push(git(["add", "--intent-to-add", "--", path])); // so that git knows the file
        }
        let Some(patch) = diff::patch(&d.text, staged, |i| i >= from && i <= to) else { return self.no("There is no change in this part") };
        let mut args = s(&["apply", "--cached", "--recount", "--whitespace=nowarn"]);
        if staged {
            args.push("--reverse".into());
        }
        args.push("-".into());
        let patch = if matches!(d.what, Diffed::New { .. }) { new_file_patch(&patch) } else { patch };
        steps.push(git(args).input(patch));
        self.act(Op::new(if staged { "Unstage this part" } else { "Stage this part" }, steps).quiet());
        if let Some(d) = &mut self.diff {
            d.mark = None;
        }
    }
    fn discard(&mut self, ctx: Option<Ctx>) {
        let Some(c) = self.file().cloned() else { return };
        if ctx == Some(Ctx::WorkDiff) {
            let Some(d) = &self.diff else { return };
            if matches!(d.what, Diffed::Staged { .. }) {
                return self.no("Unstage it first");
            }
            if matches!(d.what, Diffed::Work { conflict: false, .. }) {
                let (from, to) = d.chosen();
                let Some(patch) = diff::patch(&d.text, true, |i| i >= from && i <= to) else { return self.no("There is no change in this part") };
                let op = Op::new("Throw this part away", vec![git(["apply", "--reverse", "--recount", "--whitespace=nowarn", "-"]).input(patch)]).save(vec![c.path]);
                return self.ask("Throw this part away?", vec!["z brings it back while gitter is open.".into()], "Throw away", Then::Op(Box::new(op)), true);
            }
        }
        let mut save = vec![c.path.clone()];
        let steps = if c.kind == '?' {
            vec![Step::Remove(self.repo.root.join(&c.path))]
        } else if c.staged {
            save.extend(c.old.clone());
            if c.kind == 'A' {
                vec![self.unstage_step(&[&c.path]), Step::Remove(self.repo.root.join(&c.path))]
            } else {
                vec![git(["restore", "--staged", "--worktree", "--source=HEAD", "--"].iter().copied().chain(save.iter().map(String::as_str)))]
            }
        } else if c.conflict {
            return self.no("Take one side instead: [ for ours, ] for theirs");
        } else {
            vec![git(["restore", "--worktree", "--", &c.path])]
        };
        let title = if c.kind == '?' { "Delete the new file?" } else { "Throw its changes away?" };
        self.ask(title, vec![c.path.clone(), "z brings it back while gitter is open.".into()], if c.kind == '?' { "Delete" } else { "Throw away" }, Then::Op(Box::new(Op::new(format!("Throw away {}", c.path), steps).save(save))), true);
    }
    fn ignore(&self, line: &str) -> Then {
        // Written by git's own tools, so that it works like every other step and can be undone
        let old = std::fs::read(self.repo.root.join(".gitignore")).unwrap_or_default();
        let mut new = old.clone();
        if !new.is_empty() && !new.ends_with(b"\n") {
            new.push(b'\n');
        }
        new.extend(line.bytes().chain(*b"\n"));
        let blob = self.repo.run(&s(&["hash-object", "-w", "--stdin"]), Some(&new), &[]).unwrap_or_default();
        Then::Op(Box::new(Op::new(format!("Ignore {line}"), vec![Step::Write { blob, path: self.repo.root.join(".gitignore"), exec: false }]).save(vec![".gitignore".into()])))
    }

    fn delete(&mut self, side: Option<Side>, branch: Option<Branch>) {
        if let Some(b) = branch {
            if b.head {
                return self.no("You are on this branch. Switch to another one first.");
            }
            if let Some(remote) = b.remote.clone() {
                if b.stale {
                    return self.act(Op::new(format!("Forget {}", b.refname()), vec![git(["branch", "-dr", &b.refname()])]));
                }
                let undo = if b.here { vec![git(["push", &remote, &format!("{}:refs/heads/{}", b.id, b.name)])] } else { vec![] };
                let mut text = vec![format!("{} disappears from the server, for everybody.", b.name)];
                if !b.here {
                    text.push("You have no copy of it, so this cannot be undone.".into());
                }
                return self.ask(&format!("Delete {} on {remote}?", b.name), text, "Delete it on the server", Then::Op(Box::new(Op::new(format!("Delete {}", b.refname()), vec![git(["push", &remote, "--delete", &b.name])]).undo(undo))), true);
            }
            let mut undo = vec![git(["branch", &b.name, &b.id])];
            if let Some(u) = b.upstream.as_ref().filter(|_| !b.gone) {
                undo.push(git(["branch", "--set-upstream-to", u, &b.name]).or_not());
            }
            let op = Op::new(format!("Delete {}", b.name), vec![git(["branch", "-D", &b.name])]).undo(undo);
            let mut text = vec![if b.merged { format!("Its commits are part of {} already.", self.refs.default) } else { format!("Its commits are not in {}.", self.refs.default) }];
            text.push("z brings it back while gitter is open.".into());
            let both = b.upstream.clone().filter(|_| !b.gone).and_then(|u| self.refs.remotes.iter().find(|r| u.starts_with(&format!("{r}/"))).map(|r| (r.clone(), u[r.len() + 1..].to_string())));
            let mut m = Menu::new(format!("Delete {}?", b.name), vec![item("y", "Delete it here", "", Then::Op(Box::new(op.clone())))]);
            if let Some((r, name)) = both {
                let mut all = op;
                all.steps.push(git(["push", &r, "--delete", &name]));
                all.undo.insert(1, git(["push", &r, &format!("{}:refs/heads/{name}", b.id)]));
                m.items.push(item("s", format!("Delete it here and on {r}"), "for everybody", Then::Op(Box::new(all))));
            }
            m.items.iter_mut().for_each(|i| i.danger = true);
            m.items.push(item("n", "No", "", Then::Nothing));
            m.text = text;
            return self.popups.push(Popup::Menu(m));
        }
        match side {
            Some(Side::Tag(i)) => {
                let t = self.refs.tags[i].clone();
                self.ask(&format!("Delete the tag {}?", t.name), vec!["Only here, not on the server.".into()], "Delete", Then::Op(Box::new(Op::new(format!("Delete tag {}", t.name), vec![git(["tag", "-d", &t.name])]).undo(vec![git(["tag", &t.name, &t.id])]))), true);
            }
            Some(Side::Stash(i)) => {
                let x = self.refs.stashes[i].clone();
                self.ask("Delete this stash?", vec![x.text.clone(), "z brings it back while gitter is open.".into()], "Delete", Then::Op(Box::new(Op::new("Delete the stash", vec![git(["stash", "drop", &x.name])]).undo(vec![git(["stash", "store", "-m", &x.text, &x.id])]))), true);
            }
            Some(Side::Tree(i)) => {
                let t = self.refs.worktrees[i].clone();
                if i == 0 || t.current {
                    return self.no("This one has to stay");
                }
                self.ask("Remove this worktree?", vec![t.path.clone(), "git refuses if it has changes that are not committed. The branch stays.".into()], "Remove the folder", Then::Op(Box::new(Op::new("Remove the worktree", vec![git(["worktree", "remove", &t.path])]).undo(vec![git(["worktree", "add", &t.path, &t.branch])]))), true);
            }
            _ => {}
        }
    }
    /// Local branches that are merged, or whose upstream was deleted on the server.
    fn clean(&mut self) {
        let done: Vec<Branch> = self.refs.local.iter().filter(|b| !b.head && b.name != self.refs.default && (b.merged || b.gone) && !self.refs.worktrees.iter().any(|w| w.branch == b.name)).cloned().collect();
        if done.is_empty() {
            return self.say("Nothing to clean up: no branch is merged or gone from the server");
        }
        let (merged, gone): (Vec<&Branch>, Vec<&Branch>) = done.iter().partition(|b| b.merged);
        let op = |list: &[&Branch]| {
            let names: Vec<String> = list.iter().map(|b| b.name.clone()).collect();
            Then::Op(Box::new(Op::new(format!("Delete {} branches", names.len()), vec![git(s(&["branch", "-D"]).into_iter().chain(names))]).undo(list.iter().map(|b| git(["branch", &b.name, &b.id])).collect())))
        };
        let list = |l: &[&Branch]| l.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", ");
        let mut m = Menu::new("Branches that are done", vec![]);
        if !merged.is_empty() {
            m.text.push(format!("Merged into {}: {}", self.refs.default, list(&merged)));
            m.items.push(item("m", format!("Delete the {} merged", merged.len()), "", op(&merged)));
        }
        if !gone.is_empty() {
            m.text.push(format!("Deleted on the server, but with commits that are not in {}: {}", self.refs.default, list(&gone)));
            m.items.push(item("a", format!("Delete all {}", done.len()), "z brings them back", op(&done.iter().collect::<Vec<_>>())));
        }
        m.items.iter_mut().for_each(|i| i.danger = true);
        m.items.push(item("n", "No", "", Then::Nothing));
        self.popups.push(Popup::Menu(m));
    }

    fn undo(&mut self) {
        let Some(u) = self.undos.last().cloned() else { return self.no("gitter has done nothing yet that it could undo") };
        if let Some(head) = &u.head {
            if *head != self.refs.head {
                self.undos.pop();
                return self.no(format!("The branch has moved on since “{}”, so that cannot be undone", u.title));
            }
        }
        self.undos.pop();
        let op = Op::new(format!("Undo: {}", u.title), u.steps.clone());
        if let Some(path) = u.touched() {
            let short = |p: &std::path::PathBuf| p.strip_prefix(&self.repo.root).unwrap_or(p).display().to_string();
            let (name, all) = (short(path), u.files.iter().map(|f| short(&f.0)).collect());
            return self.ask(&format!("Undo: {}?", u.title), vec![format!("{name} has changed since, and undoing writes over that. Undo once more to get today's version back.")], "Write over it", Then::Op(Box::new(op.save(all))), true);
        }
        self.act(op);
    }

    /// Everything that can be done with what is selected.
    pub fn menu(&mut self, place: Option<(u16, u16)>) {
        let ctx = self.ctx();
        let items: Vec<Item> = KEYS.iter().filter(|e| ctx.is_some_and(|c| e.ctx.contains(&c))).map(|e| item(e.key, e.title, "", Then::Cmd(e.cmd))).collect();
        if items.is_empty() {
            return self.help();
        }
        let title = match ctx {
            Some(Ctx::Local | Ctx::Remote) => self.side_branch().map(|b| b.refname()).unwrap_or_default(),
            Some(Ctx::Commit) => self.selected_commit().map(|c| format!("{} {}", &c.id[..7], c.subject)).unwrap_or_default(),
            Some(Ctx::Wip) => "Changes".into(),
            Some(Ctx::Change | Ctx::CommitFile | Ctx::WorkDiff | Ctx::ReadDiff | Ctx::Blame) => self.path().map(|p| p.0).unwrap_or_default(),
            _ => "This".into(),
        };
        let mut m = Menu::new(title, items);
        m.place = place;
        self.popups.push(Popup::Menu(m));
    }
    fn help(&mut self) {
        let ctx = self.ctx();
        let mut items: Vec<Item> = vec![];
        for here in [true, false] {
            for e in KEYS.iter().filter(|e| if here { ctx.is_some_and(|c| e.ctx.contains(&c)) } else { e.ctx.is_empty() }) {
                items.push(item(e.key, e.title, "", Then::Cmd(e.cmd)));
            }
        }
        if let Some(r) = self.refs.remotes.first().filter(|_| self.refs.shallow) {
            items.push(item("", "Get the whole history of this shallow clone", "", Then::Op(Box::new(Op::new("Get the whole history", vec![git(["fetch", "--unshallow", r])])))));
        }
        items.push(item("", "Show everything again", "", Then::Scope(Scope::All)));
        let mut m = Menu::new("All commands", items);
        m.search = Some(Area::default());
        self.popups.push(Popup::Menu(m));
    }

    // ---- Moving ----
    fn next(&mut self, by: isize) {
        let list: &[Focus] = match self.view {
            View::Graph => &[Focus::Side, Focus::Main, Focus::Detail],
            View::Changes if self.diff.is_some() => &[Focus::Side, Focus::Main, Focus::Text],
            View::Changes => &[Focus::Side, Focus::Text],
            _ => &[Focus::Main],
        };
        let at = list.iter().position(|f| *f == self.focus).unwrap_or(0) as isize;
        self.focus = list[(at + by).rem_euclid(list.len() as isize) as usize];
        if self.focus == Focus::Main && self.view == View::Graph {
            self.shown.title = None;
        }
        self.selected();
        self.show_change(false);
    }
    pub fn current_diff(&mut self) -> Option<&mut DiffView> {
        match (&mut self.cover, self.view) {
            (Cover::Diff(d), View::Graph) => Some(d),
            (_, View::Changes) => self.diff.as_deref_mut(),
            _ => None,
        }
    }
    /// The list that the arrow keys move in, and how long it is.
    fn list(&mut self) -> (&mut List, usize) {
        let (rows, table, files) = (self.rows(), self.table_rows().len(), self.changes().len());
        match (self.view, self.focus) {
            (View::Branches, _) => (&mut self.table, table),
            (View::Graph, Focus::Side) => (&mut self.side, self.side_rows.len()),
            (View::Graph, Focus::Main) => match &mut self.cover {
                Cover::Diff(d) => (&mut d.list, d.diff.lines.len()),
                Cover::Blame(b) => (&mut b.list, b.blame.lines.len()),
                Cover::None => (&mut self.main, rows),
            },
            (View::Changes, Focus::Main) if self.diff.is_some() => {
                let d = self.diff.as_mut().unwrap();
                (&mut d.list, d.diff.lines.len())
            }
            _ => (&mut self.files, files),
        }
    }
    pub fn step(&mut self, by: isize) {
        if self.view == View::Graph && self.focus == Focus::Detail {
            let len = self.shown.detail.as_ref().map(|d| d.files.len()).unwrap_or(0);
            self.shown.file = (self.shown.file as isize + by).clamp(0, len.saturating_sub(1) as isize) as usize;
            self.shown.list.at = 1; // follow the selected file from now on
            if matches!(self.cover, Cover::Diff(_)) {
                self.open_file();
            }
            return;
        }
        let (list, len) = self.list();
        list.step(by, len);
        self.moved();
    }
    fn moved(&mut self) {
        if self.view == View::Graph && self.focus == Focus::Side {
            // A branch shows where it is in the graph while you go through the list
            if let Some(b) = self.side_branch().filter(|b| b.here).map(|b| b.id.clone()) {
                if let Some(i) = self.hist.find(&b).filter(|_| matches!(self.cover, Cover::None)) {
                    let len = self.rows();
                    self.main.go(i + usize::from(self.wip()), len);
                    if self.shown.title.is_none() {
                        self.show(b.clone(), None, b, None);
                    }
                }
            }
        }
        self.selected();
        if self.focus == Focus::Side {
            self.show_change(false);
        }
    }
    pub fn high(&mut self) -> isize {
        if self.view == View::Graph && self.focus == Focus::Detail { 8 } else { self.list().0.high.max(2) as isize }
    }

    // ---- Keys and mouse ----
    pub fn key(&mut self, key: &str) {
        self.to_end = false;
        if !self.popups.is_empty() {
            return self.popup_key(key);
        }
        if self.filtering {
            match key {
                "enter" | "down" => self.filtering = false,
                "esc" => {
                    self.filtering = false;
                    self.filter = None;
                }
                _ => {
                    self.filter.get_or_insert_default().key(key);
                }
            }
            self.make_side();
            if self.filter.as_ref().is_some_and(|f| !f.is_empty()) {
                // From the headline to the first hit
                self.side.at = self.side_rows.iter().position(|r| !matches!(r, Side::Head(..) | Side::Note(_))).unwrap_or(0);
                self.table.at = 0;
            }
            return;
        }
        if self.view == View::Changes && self.focus == Focus::Text {
            match key {
                "enter" if self.message.row == 0 && self.message.lines.len() <= 1 => self.commit(),
                "ctrl+enter" | "super+enter" | "ctrl+j" => self.commit(),
                "enter" | "alt+enter" | "shift+enter" => self.message.newline(),
                "esc" => self.focus = Focus::Side,
                "tab" => self.next(1),
                "shift+tab" => self.next(-1),
                "ctrl+x" | "ctrl+n" | "ctrl+s" => {
                    if let Some(c) = keys::find(key, None) {
                        self.command(c);
                    }
                }
                _ => {
                    self.message.key(key);
                }
            }
            return;
        }
        if let Some(cmd) = keys::find(key, self.ctx()) {
            return self.command(cmd);
        }
        let high = self.high();
        match key {
            "up" | "k" => self.step(-1),
            "down" | "j" => self.step(1),
            "pageup" | "ctrl+u" | "ctrl+b" => self.step(-high / 2),
            "pagedown" | "ctrl+d" | "ctrl+f" => self.step(high / 2),
            "home" | "g" => self.step(-(1 << 40)),
            "end" | "G" => {
                self.step(1 << 40);
                if self.view == View::Graph && self.focus == Focus::Main && matches!(self.cover, Cover::None) && !self.hist.end {
                    self.to_end = true;
                    self.hist.more();
                }
            }
            "left" | "right" if self.current_diff().is_some() && self.focus == Focus::Main => {
                let d = self.current_diff().unwrap();
                d.aside = if key == "left" { d.aside.saturating_sub(8) } else { d.aside + 8 };
            }
            "left" => self.next_to(-1),
            "right" => self.next_to(1),
            "enter" => {
                let side = self.side_rows.get(self.side.at).cloned().filter(|_| self.view == View::Graph && self.focus == Focus::Side);
                self.enter(None, side, None);
            }
            "space" if matches!(self.side_rows.get(self.side.at), Some(Side::Head(..))) && self.focus == Focus::Side => self.key("enter"),
            "esc" => self.back(),
            "ctrl+c" => self.quit = true,
            _ => {}
        }
    }
    fn next_to(&mut self, by: isize) {
        let edge = match self.focus {
            Focus::Side => by < 0,
            Focus::Detail | Focus::Text => by > 0,
            Focus::Main => self.view == View::Changes && by > 0,
        };
        if !edge {
            self.next(by);
        }
    }
    /// One step back: from marks to the diff, from there to the list, from there to everything.
    fn back(&mut self) {
        if let Some(d) = self.diff.as_mut().filter(|d| d.mark.is_some()) {
            d.mark = None;
            return;
        }
        if self.filter.take().is_some() {
            return self.make_side();
        }
        match self.view {
            View::Changes if self.focus != Focus::Side => self.focus = Focus::Side,
            View::Graph => match std::mem::replace(&mut self.cover, Cover::None) {
                Cover::Blame(mut b) if !b.before.is_empty() => {
                    let (at, path, line) = b.before.pop().unwrap();
                    let before = std::mem::take(&mut b.before);
                    self.open_blame(path, at, line as u32 + 1);
                    if let Cover::Blame(n) = &mut self.cover {
                        n.before = before;
                    }
                }
                Cover::Diff(_) => {
                    self.focus = Focus::Detail;
                }
                Cover::Blame(_) => self.focus = Focus::Main,
                Cover::None if self.shown.title.is_some() => {
                    self.shown.title = None;
                    self.shown.key = "?".into();
                    self.focus = Focus::Main;
                    self.selected();
                }
                Cover::None if self.focus != Focus::Main => self.focus = Focus::Main,
                Cover::None if self.scope != Scope::All => self.set_scope(Scope::All),
                Cover::None => {}
            },
            _ => {}
        }
        if self.alone {
            self.alone = false;
        }
    }

    fn popup_key(&mut self, key: &str) {
        let Some(mut p) = self.popups.pop() else { return };
        if key == "esc" || key == "ctrl+c" {
            return;
        }
        match &mut p {
            Popup::Text { lines, top, .. } => {
                match key {
                    "up" | "k" => *top = top.saturating_sub(1),
                    "down" | "j" => *top = (*top + 1).min(lines.len().saturating_sub(1)),
                    "pageup" => *top = top.saturating_sub(15),
                    "pagedown" => *top = (*top + 15).min(lines.len().saturating_sub(1)),
                    "y" => {
                        copy(&lines.join("\n"));
                        self.say("Copied");
                    }
                    "enter" | "q" | "space" | "`" => return,
                    _ => {}
                }
                self.popups.push(p);
            }
            Popup::Input { area, what, .. } => {
                match key {
                    "enter" => {
                        let (what, text) = (what.clone(), area.text());
                        return self.entered(what, text);
                    }
                    "alt+enter" | "shift+enter" if matches!(what, What::Reword(_) | What::RebaseWord(_)) => area.newline(),
                    _ => {
                        area.key(key);
                    }
                }
                self.popups.push(p);
            }
            Popup::Menu(m) => {
                let found = m.found();
                match key {
                    "enter" => {
                        if let Some(i) = found.get(m.list.at) {
                            let then = m.items[*i].then.clone();
                            return self.then(then);
                        }
                    }
                    "up" | "shift+tab" => m.list.step(-1, found.len()),
                    "down" | "tab" => m.list.step(1, found.len()),
                    "pageup" => m.list.step(-10, found.len()),
                    "pagedown" => m.list.step(10, found.len()),
                    _ => {
                        if let Some(s) = &mut m.search {
                            if s.key(key) {
                                m.list = List { high: m.list.high, ..Default::default() };
                            }
                        } else if let Some(i) = m.items.iter().position(|i| i.key == key) {
                            let then = m.items[i].then.clone();
                            return self.then(then);
                        } else if key == "k" || key == "j" {
                            m.list.step(if key == "k" { -1 } else { 1 }, found.len());
                        } else if key == "q" {
                            return;
                        }
                    }
                }
                self.popups.push(p);
            }
            Popup::Plan(plan) => {
                // On screen the newest is at the top, as in the graph
                let len = plan.items.len();
                let at = plan.list.at.min(len - 1);
                let swap = |plan: &mut Plan, to: usize| {
                    plan.items.swap(at, to);
                    plan.list.at = to;
                };
                match key {
                    "up" | "k" => plan.list.at = (at + 1).min(len - 1),
                    "down" | "j" => plan.list.at = at.saturating_sub(1),
                    "K" | "shift+up" | "alt+up" if at + 1 < len => swap(plan, at + 1),
                    "J" | "shift+down" | "alt+down" if at > 0 => swap(plan, at - 1),
                    "p" => plan.items[at].0 = Do::Pick,
                    "s" => plan.items[at].0 = Do::Squash,
                    "f" => plan.items[at].0 = Do::Fixup,
                    "d" => plan.items[at].0 = if plan.items[at].0 == Do::Drop { Do::Pick } else { Do::Drop },
                    "r" | "w" => {
                        let c = plan.items[at].1.clone();
                        let text = plan.items[at].2.clone().unwrap_or_else(|| self.repo.read(&["show", "-s", "--format=%B", &c.id]).unwrap_or_default().trim_end().to_string());
                        self.popups.push(p);
                        return self.typed(What::RebaseWord(at), "Change the message", "alt+enter for a new line", &text);
                    }
                    "enter" => {
                        let Popup::Plan(plan) = p else { return };
                        return self.run_plan(plan);
                    }
                    "q" => return,
                    _ => {}
                }
                self.popups.push(p);
            }
        }
    }

    pub fn paste(&mut self, text: &str) {
        match self.popups.last_mut() {
            Some(Popup::Input { area, .. }) => area.insert(text),
            Some(Popup::Menu(Menu { search: Some(area), .. })) => area.insert(text),
            Some(_) => {}
            None if self.filtering => {
                self.filter.get_or_insert_default().insert(text.lines().next().unwrap_or(""));
                self.make_side();
            }
            None if self.view == View::Changes && self.focus == Focus::Text => self.message.insert(text),
            None => {}
        }
    }

    pub fn hit(&self, x: u16, y: u16) -> Option<&(Rect, Hit)> {
        self.hits.iter().rev().find(|(r, _)| r.contains((x, y).into()))
    }
    /// True if something has to be drawn again.
    pub fn moved_mouse(&mut self, x: u16, y: u16) -> bool {
        let before = self.hit(self.mouse.0, self.mouse.1).map(|h| h.0);
        self.mouse = (x, y);
        self.drag.is_some() || before != self.hit(x, y).map(|h| h.0)
    }
    pub fn wheel(&mut self, by: isize, x: u16, y: u16) {
        if let Some(p) = self.popups.last_mut() {
            match p {
                Popup::Menu(m) => {
                    let len = m.found().len();
                    m.list.scroll(by, len);
                }
                Popup::Text { lines, top, .. } => *top = (*top as isize + by).clamp(0, lines.len().saturating_sub(1) as isize) as usize,
                _ => {}
            }
            return;
        }
        let (rows, table, files) = (self.rows(), self.table_rows().len(), self.changes().len());
        match self.hit(x, y).map(|h| h.1.clone()) {
            Some(Hit::Side(_)) => self.side.scroll(by, self.side_rows.len()),
            Some(Hit::Focus(Focus::Side)) if self.view == View::Graph => self.side.scroll(by, self.side_rows.len()),
            Some(Hit::File(_) | Hit::Stage(_)) => self.files.scroll(by, files),
            Some(Hit::Focus(Focus::Side)) => self.files.scroll(by, files),
            Some(Hit::Row(_)) => self.table.scroll(by, table),
            Some(Hit::Shown(_) | Hit::Focus(Focus::Detail)) => {
                self.shown.list.at = 0;
                self.shown.list.top = (self.shown.list.top as isize + by).max(0) as usize;
            }
            _ => match (&mut self.cover, self.view) {
                (Cover::Diff(d), View::Graph) => d.list.scroll(by, d.diff.lines.len()),
                (Cover::Blame(b), View::Graph) => {
                    b.list.scroll(by, b.blame.lines.len());
                    self.selected();
                }
                (Cover::None, View::Graph) => {
                    self.main.scroll(by, rows);
                    self.selected();
                }
                (_, View::Changes) => {
                    if let Some(d) = &mut self.diff {
                        d.list.scroll(by, d.diff.lines.len());
                    }
                }
                (_, View::Branches) => self.table.scroll(by, table),
                _ => {}
            },
        }
    }
    pub fn press(&mut self, x: u16, y: u16, right: bool) {
        self.mouse = (x, y);
        let hit = self.hit(x, y).map(|h| h.1.clone());
        let twice = hit.is_some() && self.click.0 == hit && self.click.1.elapsed() < Duration::from_millis(400);
        self.click = (if twice { None } else { hit.clone() }, Instant::now());
        if !self.popups.is_empty() {
            match hit {
                Some(Hit::Popup(i)) => {
                    match self.popups.last_mut() {
                        Some(Popup::Menu(m)) => m.list.at = i,
                        Some(Popup::Plan(p)) => {
                            p.list.at = i;
                            return;
                        }
                        _ => {}
                    }
                    self.popup_key("enter");
                }
                Some(Hit::Inside) => {}
                _ => {
                    self.popups.pop();
                }
            }
            return;
        }
        self.filtering = false;
        match hit {
            Some(Hit::View(v)) => self.set_view(v),
            Some(Hit::Do(c)) => self.command(c),
            Some(Hit::Side(i)) => {
                self.focus = Focus::Side;
                self.side.at = i;
                self.moved();
                if right {
                    self.menu(Some((x, y)));
                } else if matches!(self.side_rows.get(i), Some(Side::Head(..))) {
                    self.key("enter");
                } else if twice {
                    self.command(Cmd::Switch);
                } else {
                    self.drag = Some(i);
                }
            }
            Some(Hit::Main(i)) => {
                self.focus = Focus::Main;
                self.shown.title = None;
                self.main.at = i;
                self.selected();
                if right {
                    self.menu(Some((x, y)));
                } else if twice {
                    self.key("enter");
                }
            }
            Some(Hit::File(i) | Hit::Stage(i)) => {
                let stage = matches!(hit, Some(Hit::Stage(_)));
                self.focus = Focus::Side;
                self.files.at = i;
                self.show_change(false);
                if right {
                    self.menu(Some((x, y)));
                } else if stage {
                    self.command(Cmd::Stage);
                } else if self.narrow {
                    self.key("enter");
                }
            }
            Some(Hit::Shown(i)) => {
                self.focus = Focus::Detail;
                self.shown.file = i;
                self.open_file();
                if right {
                    self.menu(Some((x, y)));
                }
            }
            Some(Hit::Line(i)) => {
                self.focus = Focus::Main;
                let (list, len) = self.list();
                list.at = i.min(len.saturating_sub(1));
                self.selected();
                if right {
                    self.menu(Some((x, y)));
                } else if twice && matches!(self.cover, Cover::Blame(_)) {
                    self.key("enter");
                }
            }
            Some(Hit::Row(i)) => {
                self.table.at = i;
                if right {
                    self.menu(Some((x, y)));
                } else if twice {
                    self.command(Cmd::Switch);
                }
            }
            Some(Hit::Commit) => self.commit(),
            Some(Hit::Sort(i)) => self.sort = i,
            Some(Hit::Focus(f)) => {
                self.focus = f;
                self.selected();
            }
            _ => {}
        }
    }
    /// A branch was dropped on another one.
    pub fn release(&mut self, x: u16, y: u16) {
        let Some(from) = self.drag.take() else { return };
        let Some(Hit::Side(to)) = self.hit(x, y).map(|h| h.1.clone()) else { return };
        let find = |i: usize| match self.side_rows.get(i) {
            Some(Side::Local(i)) => self.refs.local.get(*i),
            Some(Side::Remote(i)) => self.refs.remote.get(*i).filter(|b| b.here),
            _ => None,
        };
        let (Some(a), Some(b)) = (find(from).cloned(), find(to).cloned()) else { return };
        if from == to {
            return;
        }
        let (x_name, y_name) = (a.refname(), b.refname());
        let mut items = vec![];
        let on = |b: &Branch, steps: Vec<Step>, title: String| {
            let mut all = if b.head { vec![] } else { vec![git(["switch", &b.name])] };
            all.extend(steps);
            Then::Op(Box::new(Op::new(title, all).back(if b.head { Back::Keep } else { Back::None })))
        };
        if b.remote.is_none() {
            items.push(item("m", format!("Merge {x_name} into {y_name}"), "", on(&b, vec![git(["-c", "merge.autoStash=true", "merge", "--no-edit", &x_name])], format!("Merge {x_name} into {y_name}"))));
        }
        if a.remote.is_none() {
            items.push(item("e", format!("Rebase {x_name} onto {y_name}"), "", on(&a, vec![git(["-c", "rebase.autoStash=true", "rebase", &y_name])], format!("Rebase {x_name} onto {y_name}"))));
        }
        if !items.is_empty() {
            let mut m = Menu::new(format!("{x_name} → {y_name}"), items);
            m.place = Some((x, y));
            self.popups.push(Popup::Menu(m));
        }
    }
    pub fn focus_gained(&mut self) {
        self.message(Msg::Files(true));
        // Names that are older than ten minutes: ask again, but only if you are looking
        if self.set.server && self.server.values().any(|s| now() - s.time > 600) {
            self.ask_server(false);
        }
    }
    pub fn save_draft(&self) {
        let file = self.repo.dir.join("GITTER_MSG");
        if self.message.is_empty() || self.amend {
            let _ = std::fs::remove_file(file);
        } else {
            let _ = std::fs::write(file, self.message.text());
        }
    }
    pub fn checked(&self) -> String {
        let asking = self.server.values().any(|s| s.asking);
        let time = self.server.values().map(|s| s.time).min().unwrap_or(0);
        if asking { "asking the server …".into() } else if self.server.values().any(|s| s.error.is_some()) { "the server does not answer".into() } else if time > 0 { format!("branches checked {}", ago_long(time)) } else { String::new() }
    }
}

fn pull_step(more: &[&str]) -> Step {
    git(["-c", "rebase.autoStash=true", "-c", "merge.autoStash=true", "pull"].iter().chain(more).copied()).env("GIT_EDITOR", "true")
}
/// The diff of a file that git does not know yet names /dev/null; after `add -N` it is an empty file.
fn new_file_patch(patch: &str) -> String {
    let path = patch.lines().find_map(|l| l.strip_prefix("+++ b/")).unwrap_or("").to_string();
    patch.lines().filter(|l| !l.starts_with("new file mode") && !l.starts_with("index ")).map(|l| if l == "--- /dev/null" { format!("--- a/{path}\n") } else { format!("{l}\n") }).collect()
}
/// Splits like a shell does: spaces, and quotes that keep them.
pub fn words(text: &str) -> Vec<String> {
    let (mut out, mut now, mut quote, mut any) = (vec![], String::new(), None, false);
    for c in text.chars() {
        match (c, quote) {
            (c, Some(q)) if c == q => quote = None,
            ('"' | '\'', None) => {
                quote = Some(c);
                any = true;
            }
            (c, None) if c.is_whitespace() => {
                if any || !now.is_empty() {
                    out.push(std::mem::take(&mut now));
                }
                any = false;
            }
            (c, _) => now.push(c),
        }
    }
    if any || !now.is_empty() {
        out.push(now);
    }
    out
}

// ---- The world outside ----
fn quietly(program: &str, args: &[&str]) -> bool {
    use std::process::{Command, Stdio};
    let child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    child.map(|mut c| std::thread::spawn(move || c.wait())).is_ok()
}
pub fn open_web(url: &str) {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return;
    }
    if cfg!(target_os = "macos") {
        quietly("open", &[url]);
    } else if cfg!(windows) {
        quietly("explorer", &[url]);
    } else {
        quietly("xdg-open", &[url]);
    }
}
pub fn copy(text: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let tools: &[(&str, &[&str])] = if cfg!(target_os = "macos") { &[("pbcopy", &[])] } else if cfg!(windows) { &[("clip", &[])] } else { &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"]), ("xsel", &["-ib"])] };
    for (tool, args) in tools {
        if let Ok(mut c) = Command::new(tool).args(*args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            let ok = c.stdin.take().is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok());
            if ok && c.wait().is_ok_and(|s| s.success()) {
                return;
            }
        }
    }
    // Over ssh, the terminal can do it
    let mut out = std::io::stdout();
    let _ = write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()));
    let _ = out.flush();
}
fn base64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in data.chunks(3) {
        let n = (part[0] as u32) << 16 | (*part.get(1).unwrap_or(&0) as u32) << 8 | *part.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= part.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// Inside the terminal of Neovim, files open in that Neovim and not in a second one.
/// `GitterOpen(path, line)` and `GitterDiff(path)` in your settings change how.
fn lua(code: &str, args: &[&str]) -> bool {
    let Some(server) = std::env::var_os("NVIM") else { return false };
    let quoted: Vec<String> = args.iter().map(|a| format!("'{}'", a.replace('\'', "''"))).collect();
    let call = format!("luaeval('{}', [{}])", code.replace('\'', "''"), quoted.join(","));
    std::process::Command::new("nvim").arg("--server").arg(server).args(["--remote-expr", &call]).output().is_ok_and(|o| o.status.success())
}
fn open_in_editor(path: &Path, line: u32) -> bool {
    let code = "(function(a) vim.schedule(function() if type(GitterOpen) == 'function' then return GitterOpen(a[1], tonumber(a[2])) end for _, w in ipairs(vim.api.nvim_tabpage_list_wins(0)) do if vim.bo[vim.api.nvim_win_get_buf(w)].buftype == '' then vim.api.nvim_set_current_win(w) break end end vim.cmd.stopinsert() vim.cmd.edit(vim.fn.fnameescape(a[1])) pcall(vim.api.nvim_win_set_cursor, 0, { tonumber(a[2]), 0 }) end) return 1 end)(_A)";
    lua(code, &[&path.to_string_lossy(), &line.to_string()])
}
fn diff_in_editor(path: &Path) -> bool {
    std::env::var_os("NVIM").is_some() && lua("(function(a) if type(GitterDiff) ~= 'function' then error('no') end vim.schedule(function() GitterDiff(a[1]) end) return 1 end)(_A)", &[&path.to_string_lossy()])
}
fn tell_editor(command: &str) {
    if std::env::var_os("NVIM").is_some() {
        let command = command.to_string();
        std::thread::spawn(move || lua("(function(a) vim.schedule(function() vim.cmd(a[1]) vim.api.nvim_exec_autocmds('User', { pattern = 'GitterDone' }) end) return 1 end)(_A)", &[&command]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_things() {
        assert_eq!(words("commit -m 'a b' \"\" x"), ["commit", "-m", "a b", "", "x"]);
        assert_eq!((base64(b"abc"), base64(b"ab"), base64(b"a")), ("YWJj".into(), "YWI=".into(), "YQ==".into()));
        let mut l = List { at: 0, top: 0, high: 10 };
        l.step(50, 30);
        assert_eq!((l.at, l.top), (29, 20));
        l.scroll(-15, 30);
        assert_eq!((l.at, l.top), (14, 5));
    }
}

/// "Delete x" was the question, "Deleted x" is the answer.
fn past(title: &str) -> String {
    let (word, rest) = title.split_once(' ').map(|(a, b)| (a, format!(" {b}"))).unwrap_or((title, String::new()));
    let done = match word {
        "Commit" => "Committed",
        "Amend" => "Amended",
        "Push" => "Pushed",
        "Pull" => "Pulled",
        "Fetch" => "Fetched",
        "Delete" => "Deleted",
        "Merge" => "Merged",
        "Rebase" => "Rebased",
        "Undo:" => "Undone:",
        "Stash" => "Put aside",
        "Rename" => "Renamed",
        "Discard" => "Discarded",
        "Revert" => "Reverted",
        "Tag" => "Tagged",
        _ => word,
    };
    format!("{done}{rest}")
}
