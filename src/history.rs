//! The list of commits. git runs next to gitter and writes only as fast as the list is
//! read, so a repository with a million commits opens as quickly as a small one.

use crate::app::Msg;
use crate::git::{Commit, Refs, Repo};
use crate::graph::{Graph, Row};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::sync::mpsc::{Receiver, Sender, SyncSender, sync_channel};

#[derive(Clone, PartialEq, Debug)]
pub enum Scope {
    All,
    /// One branch, tag or commit.
    One(String),
    /// Words in messages, @author, file:path, code:text
    Search(String),
    File(String),
}

#[derive(Default)]
pub struct History {
    pub commits: Vec<Commit>,
    pub rows: Vec<Row>,
    graph: Graph,
    index: HashMap<Box<str>, usize>,
    pub turn: u32,
    pub end: bool,
    pub error: Option<String>,
    more: Option<SyncSender<()>>,
    asked: usize,
    head: Option<String>,
    open: bool,
}

const PART: usize = 400;

pub fn arguments(scope: &Scope, refs: &Refs) -> Vec<String> {
    let mut a: Vec<String> = ["log", "--format=%H%x1f%P%x1f%an%x1f%ct%x1f%s", "--no-show-signature"].map(String::from).to_vec();
    let everything = |a: &mut Vec<String>| {
        if !refs.head.is_empty() {
            a.push("HEAD".into());
        }
        a.extend(["--branches", "--tags", "--remotes"].map(String::from));
    };
    match scope {
        Scope::All => {
            a.push("--date-order".into());
            everything(&mut a);
        }
        Scope::One(name) => a.extend(["--date-order".into(), name.clone(), "--".into()]),
        Scope::File(path) => a.extend(["--follow".into(), "--".into(), path.clone()]),
        Scope::Search(text) => {
            let (mut words, mut paths) = (vec![], vec![]);
            for w in text.split_whitespace() {
                if let Some(name) = w.strip_prefix('@') {
                    a.push(format!("--author={name}"));
                } else if let Some(p) = w.strip_prefix("file:") {
                    paths.push(format!(":(icase)*{p}*"));
                } else if let Some(p) = w.strip_prefix("code:") {
                    a.push(format!("-S{p}"));
                } else {
                    words.push(w);
                }
            }
            a.extend(["--regexp-ignore-case".into(), "--fixed-strings".into()]);
            if !words.is_empty() {
                a.push(format!("--grep={}", words.join(" ")));
            }
            everything(&mut a);
            a.push("--".into());
            a.extend(paths);
        }
    }
    a
}

impl History {
    pub fn start(&mut self, repo: &Repo, scope: &Scope, refs: &Refs, open: bool, tx: &Sender<Msg>) {
        let turn = self.turn + 1;
        let head = (*scope == Scope::All || matches!(scope, Scope::One(n) if *n == refs.branch)).then(|| refs.head.clone()).filter(|h| !h.is_empty());
        let (more, wait) = sync_channel(2);
        *self = History { turn, more: Some(more), graph: Graph::new(head.as_deref(), open), head, open, ..Default::default() };
        let (repo, args, tx) = (repo.clone(), arguments(scope, refs), tx.clone());
        std::thread::spawn(move || read(repo, args, turn, tx, wait));
        self.more();
    }

    /// Ask for the next part, once.
    pub fn more(&mut self) {
        if self.end || self.asked > self.commits.len() {
            return;
        }
        if let Some(more) = &self.more {
            if more.try_send(()).is_ok() {
                self.asked = self.commits.len() + PART;
            }
        }
    }

    pub fn add(&mut self, commits: Vec<Commit>, end: bool) {
        for c in commits {
            self.rows.push(self.graph.row(&c.id, &c.parents));
            self.index.insert(c.id.clone(), self.commits.len());
            self.commits.push(c);
        }
        self.asked = self.commits.len();
        self.end = end;
    }

    /// Draw again, because there are changes now that hang above the current commit, or no longer.
    pub fn redraw(&mut self, open: bool) {
        if self.open == open || self.head.is_none() {
            return;
        }
        self.open = open;
        self.graph = Graph::new(self.head.as_deref(), open);
        self.rows = self.commits.iter().map(|c| self.graph.row(&c.id, &c.parents)).collect();
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied().or_else(|| if id.len() >= 4 && id.len() < 40 { self.commits.iter().position(|c| c.id.starts_with(id)) } else { None })
    }
}

fn read(repo: Repo, args: Vec<String>, turn: u32, tx: Sender<Msg>, wait: Receiver<()>) {
    let child = repo.command(&args).env("GIT_OPTIONAL_LOCKS", "0").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let Ok(mut child) = child else { return };
    let mut lines = BufReader::with_capacity(1 << 16, child.stdout.take().unwrap()).split(b'\n');
    // This ends when the list is thrown away: nobody asks any more
    'parts: while wait.recv().is_ok() {
        let mut part = Vec::with_capacity(PART);
        while part.len() < PART {
            let Some(Ok(line)) = lines.next() else {
                let mut error = None;
                if part.is_empty() {
                    let out = child.wait_with_output();
                    error = out.ok().filter(|o| !o.status.success()).map(|o| String::from_utf8_lossy(&o.stderr).trim().to_string());
                } else {
                    let _ = child.wait();
                }
                let _ = tx.send(Msg::Commits { turn, part, end: true, error });
                return;
            };
            let line = String::from_utf8_lossy(&line);
            let f: Vec<&str> = line.splitn(5, '\u{1f}').collect();
            if f.len() == 5 {
                part.push(Commit { id: f[0].into(), parents: f[1].split_whitespace().map(Into::into).collect(), author: f[2].into(), time: f[3].parse().unwrap_or(0), subject: f[4].into() });
            }
        }
        if tx.send(Msg::Commits { turn, part, end: false, error: None }).is_err() {
            break 'parts;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}
