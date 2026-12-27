//! Everything that talks to git. gitter runs the git you have installed, so your settings,
//! hooks, credentials and signing work as they always do.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SEP: char = '\u{1f}';

#[derive(Clone)]
pub struct Repo {
    pub root: PathBuf,
    pub dir: PathBuf,
    /// Shared by all worktrees: refs and objects live here.
    pub common: PathBuf,
}

#[derive(Clone, Default, Debug)]
pub struct Branch {
    pub name: String,
    pub remote: Option<String>,
    pub id: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Its upstream was deleted on the server.
    pub gone: bool,
    pub time: i64,
    pub author: String,
    pub subject: String,
    pub head: bool,
    /// Its commits are on this computer. False for a name that only the server knows.
    pub here: bool,
    /// Still listed here, but no longer on the server.
    pub stale: bool,
    pub merged: bool,
}

impl Branch {
    /// What to call it in a git command.
    pub fn refname(&self) -> String {
        match &self.remote {
            Some(r) => format!("{r}/{}", self.name),
            None => self.name.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Tag {
    pub name: String,
    pub id: String,
    pub time: i64,
}
#[derive(Clone, Debug)]
pub struct Stash {
    pub name: String,
    pub id: String,
    pub time: i64,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct Worktree {
    pub path: String,
    pub branch: String,
    pub current: bool,
}
#[derive(Clone, Debug)]
pub struct Pull {
    pub number: u32,
    pub title: String,
    pub branch: String,
    pub author: String,
    pub url: String,
    pub draft: bool,
    /// From somebody's copy of the project: its branch only has the same name as one of yours.
    pub fork: bool,
}
impl Pull {
    pub fn is_for(&self, b: &Branch) -> bool {
        !self.fork && self.branch == b.name
    }
}

#[derive(Clone, Default)]
pub struct Refs {
    pub local: Vec<Branch>,
    pub remote: Vec<Branch>,
    pub tags: Vec<Tag>,
    pub stashes: Vec<Stash>,
    pub worktrees: Vec<Worktree>,
    pub remotes: Vec<String>,
    pub head: String,
    /// Empty when HEAD is not on a branch.
    pub branch: String,
    pub default: String,
    pub shallow: bool,
    /// "merge", "rebase", "cherry-pick", "revert" or "bisect" while one is unfinished.
    pub doing: Option<String>,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    pub old: Option<String>,
    pub kind: char,
    pub staged: bool,
    pub conflict: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct Status {
    pub staged: Vec<Change>,
    pub work: Vec<Change>,
}
impl Status {
    pub fn total(&self) -> usize {
        let mut names: Vec<&str> = self.staged.iter().chain(&self.work).map(|c| c.path.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        names.len()
    }
    pub fn conflicts(&self) -> usize {
        self.work.iter().filter(|c| c.conflict).count()
    }
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub id: Box<str>,
    pub parents: Vec<Box<str>>,
    pub author: Box<str>,
    pub time: i64,
    pub subject: Box<str>,
}

#[derive(Clone, Default)]
pub struct Detail {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub time: i64,
    pub committer: String,
    pub message: String,
    pub signed: char,
    pub files: Vec<FileStat>,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct FileStat {
    pub path: String,
    pub old: Option<String>,
    pub kind: char,
    pub add: u32,
    pub del: u32,
    pub binary: bool,
}

#[derive(Clone)]
pub struct BlameLine {
    pub commit: usize,
    pub text: String,
}
#[derive(Clone, Default)]
pub struct Blame {
    pub commits: Vec<BlameCommit>,
    pub lines: Vec<BlameLine>,
}
#[derive(Clone, Default)]
pub struct BlameCommit {
    pub id: String,
    pub author: String,
    pub time: i64,
    pub subject: String,
    pub previous: Option<(String, String)>,
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Repo {
    pub fn find(from: &Path) -> Result<Repo, String> {
        let out = Command::new("git").arg("-C").arg(from).args(["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"]).output().map_err(|e| format!("git could not be started: {e}"))?;
        if !out.status.success() {
            return Err(text(&out.stderr).trim().to_string());
        }
        let out = text(&out.stdout);
        let mut lines = out.lines().map(PathBuf::from);
        match (lines.next(), lines.next(), lines.next()) {
            (Some(root), Some(dir), Some(common)) => Ok(Repo { root, dir, common }),
            _ => Err("This repository has no files (it is bare)".into()),
        }
    }

    pub fn command<S: AsRef<str>>(&self, args: &[S]) -> Command {
        let mut c = Command::new("git");
        c.current_dir(&self.root).args(["-c", "core.quotepath=off"]).args(args.iter().map(|a| a.as_ref())).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
        c
    }

    /// For reading. Never takes a lock, so it cannot get in the way of another git.
    pub fn read(&self, args: &[&str]) -> Result<String, String> {
        let out = self.command(args).env("GIT_OPTIONAL_LOCKS", "0").output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(text(&out.stdout)) } else { Err(text(&out.stderr).trim().to_string()) }
    }
    fn line(&self, args: &[&str]) -> String {
        self.read(args).unwrap_or_default().trim().to_string()
    }

    /// For changing something. Gives back everything git said.
    pub fn run(&self, args: &[String], input: Option<&[u8]>, env: &[(String, String)]) -> Result<String, String> {
        let mut c = self.command(args);
        c.envs(env.iter().map(|(k, v)| (k, v))).stdout(Stdio::piped()).stderr(Stdio::piped());
        if input.is_some() {
            c.stdin(Stdio::piped());
        }
        if std::env::var_os("GIT_SSH_COMMAND").is_none() && self.line(&["config", "core.sshCommand"]).is_empty() {
            c.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes"); // a question from ssh would draw over the screen
        }
        let mut child = c.spawn().map_err(|e| e.to_string())?;
        if let (Some(data), Some(mut pipe)) = (input, child.stdin.take()) {
            let data = data.to_vec();
            std::thread::spawn(move || {
                let _ = pipe.write_all(&data);
            });
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let said = format!("{}{}", text(&out.stdout), text(&out.stderr)).trim().to_string();
        if out.status.success() { Ok(said) } else { Err(said) }
    }

    pub fn refs(&self) -> Refs {
        let format = ["%(refname)", "%(objectname)", "%(*objectname)", "%(upstream:short)", "%(upstream:track,nobracket)", "%(committerdate:unix)%(creatordate:unix)", "%(authorname)", "%(HEAD)", "%(symref)", "%(contents:subject)"].join(&SEP.to_string());
        // Each of these is a program of its own: start them together
        let (list, stashes, trees, remotes, head, branch) = std::thread::scope(|s| {
            let list = s.spawn(|| self.read(&["for-each-ref", &format!("--format={format}"), "refs/heads", "refs/remotes", "refs/tags"]).unwrap_or_default());
            let stashes = s.spawn(|| self.read(&["stash", "list", "--format=%gd%x1f%H%x1f%ct%x1f%gs"]).unwrap_or_default());
            let trees = s.spawn(|| self.read(&["worktree", "list", "--porcelain"]).unwrap_or_default());
            let remotes = s.spawn(|| self.read(&["remote"]).unwrap_or_default());
            let head = s.spawn(|| self.line(&["rev-parse", "--verify", "-q", "HEAD"]));
            let branch = s.spawn(|| self.line(&["symbolic-ref", "--short", "-q", "HEAD"]));
            (list.join().unwrap(), stashes.join().unwrap(), trees.join().unwrap(), remotes.join().unwrap(), head.join().unwrap(), branch.join().unwrap())
        });
        let mut r = Refs { head, branch, remotes: remotes.lines().map(String::from).collect(), shallow: self.common.join("shallow").exists(), doing: self.doing(), ..Default::default() };
        let mut default = String::new();
        for line in list.lines() {
            let f: Vec<&str> = line.splitn(10, SEP).collect();
            if f.len() < 10 {
                continue;
            }
            // Both dates are the same for a branch, and only one is there for a tag
            let time = f[5].get(..10).and_then(|t| t.parse().ok()).unwrap_or(0);
            let mut b = Branch { id: f[1].into(), time, author: f[6].into(), subject: f[9].into(), here: true, ..Default::default() };
            if let Some(name) = f[0].strip_prefix("refs/heads/") {
                b.name = name.into();
                b.upstream = (!f[3].is_empty()).then(|| f[3].to_string());
                b.gone = f[4] == "gone";
                for part in f[4].split(", ") {
                    if let Some(n) = part.strip_prefix("ahead ") {
                        b.ahead = n.parse().unwrap_or(0);
                    } else if let Some(n) = part.strip_prefix("behind ") {
                        b.behind = n.parse().unwrap_or(0);
                    }
                }
                b.head = f[7] == "*";
                r.local.push(b);
            } else if let Some(full) = f[0].strip_prefix("refs/remotes/") {
                let Some(remote) = r.remotes.iter().filter(|m| full.starts_with(&format!("{m}/"))).max_by_key(|m| m.len()).cloned() else { continue };
                b.name = full[remote.len() + 1..].into();
                if b.name == "HEAD" {
                    if default.is_empty() || remote == "origin" {
                        default = f[8].strip_prefix(&format!("refs/remotes/{remote}/")).unwrap_or("").into();
                    }
                    continue;
                }
                b.remote = Some(remote);
                r.remote.push(b);
            } else if let Some(name) = f[0].strip_prefix("refs/tags/") {
                r.tags.push(Tag { name: name.into(), id: if f[2].is_empty() { f[1] } else { f[2] }.into(), time });
            }
        }
        r.default = if !default.is_empty() {
            default
        } else {
            ["main", "master", "trunk", "develop"].iter().find(|n| r.local.iter().chain(&r.remote).any(|b| b.name == **n)).map(|n| n.to_string()).unwrap_or_else(|| r.branch.clone())
        };
        r.local.sort_by_key(|b| (!b.head, std::cmp::Reverse(b.time)));
        r.remote.sort_by_key(|b| (b.remote.clone(), b.name != r.default, std::cmp::Reverse(b.time)));
        r.tags.sort_by_key(|t| std::cmp::Reverse(t.time));
        for line in stashes.lines() {
            let f: Vec<&str> = line.splitn(4, SEP).collect();
            if f.len() == 4 {
                r.stashes.push(Stash { name: f[0].into(), id: f[1].into(), time: f[2].parse().unwrap_or(0), text: f[3].into() });
            }
        }
        for block in trees.split("\n\n").filter(|b| !b.trim().is_empty()) {
            let get = |key: &str| block.lines().find_map(|l| l.strip_prefix(key)).unwrap_or("").to_string();
            let path = get("worktree ");
            r.worktrees.push(Worktree { current: Path::new(&path) == self.root, branch: get("branch refs/heads/"), path });
        }
        if let Ok(merged) = self.read(&["branch", "--merged", &r.trunk(), "--format=%(refname:short)"]) {
            for b in &mut r.local {
                b.merged = b.name != r.default && merged.lines().any(|m| m == b.name);
            }
        }
        r
    }

    fn doing(&self) -> Option<String> {
        let has = |p: &str| self.dir.join(p).exists();
        Some(
            if has("rebase-merge") || has("rebase-apply") {
                "rebase"
            } else if has("MERGE_HEAD") {
                "merge"
            } else if has("CHERRY_PICK_HEAD") {
                "cherry-pick"
            } else if has("REVERT_HEAD") {
                "revert"
            } else if has("BISECT_LOG") {
                "bisect"
            } else {
                return None;
            }
            .to_string(),
        )
    }

    /// Asks the server for the name of every branch. Downloads no commits.
    /// This is how gitter knows branches that a `--single-branch` or `--depth` clone left out.
    pub fn server_branches(&self, remote: &str) -> Result<(Vec<(String, String)>, Option<String>), String> {
        let args: Vec<String> = ["ls-remote", "--symref", remote, "HEAD", "refs/heads/*"].iter().map(|s| s.to_string()).collect();
        let out = self.run(&args, None, &[])?;
        Ok(parse_ls_remote(&out))
    }

    /// Whether `git fetch` already brings this branch.
    pub fn fetches(&self, remote: &str, branch: &str) -> bool {
        let specs = self.read(&["config", "--get-all", &format!("remote.{remote}.fetch")]).unwrap_or_default();
        specs.lines().any(|s| {
            let source = s.trim_start_matches('+').split(':').next().unwrap_or("");
            match source.strip_suffix('*') {
                Some(prefix) => format!("refs/heads/{branch}").starts_with(prefix),
                None => source == format!("refs/heads/{branch}"),
            }
        })
    }

    pub fn status(&self) -> Status {
        parse_status(&self.read(&["status", "--porcelain=v2", "-z", "--untracked-files=all"]).unwrap_or_default())
    }

    pub fn detail(&self, id: &str) -> Result<Detail, String> {
        let format = "--format=%H%x1f%P%x1f%an%x1f%at%x1f%cn%x1f%G?%x1f%B%x1e";
        let out = self.read(&["show", "-s", format, id])?;
        let f: Vec<&str> = out.trim_end_matches(['\n', '\u{1e}']).splitn(7, SEP).collect();
        if f.len() < 7 {
            return Err("git show gave an unexpected answer".into());
        }
        let parents: Vec<String> = f[1].split_whitespace().map(String::from).collect();
        let files = self.files(parents.first().map(String::as_str), id);
        Ok(Detail { id: f[0].into(), author: f[2].into(), time: f[3].parse().unwrap_or(0), committer: f[4].into(), signed: f[5].chars().next().unwrap_or('N'), message: f[6].trim_end().into(), parents, files })
    }

    /// Files that differ between two commits. Without `from`: everything in `to`.
    /// An empty `to` means the files as they are on disk.
    pub fn files(&self, from: Option<&str>, to: &str) -> Vec<FileStat> {
        let run = |what: &str| {
            let mut args = vec!["diff-tree", "-r", "-M", "-z", "--no-commit-id", "--root", what];
            match (from, to) {
                (Some(f), "") => args = vec!["diff", "-M", "-z", what, f],
                (Some(f), t) => args.extend([f, t]),
                (None, t) => args.push(t),
            }
            self.read(&args).unwrap_or_default()
        };
        parse_files(&run("--name-status"), &run("--numstat"))
    }

    /// The text diff of one file, or of all when there is no path.
    pub fn diff(&self, what: &Diffed, context: u32, spaces: bool) -> String {
        let c = format!("-U{context}");
        let mut args: Vec<&str> = vec!["-c", "core.quotepath=off", "-c", "diff.noprefix=false", "-c", "diff.mnemonicPrefix=false", "diff", "--no-color", "--no-ext-diff", "-M", &c];
        if spaces {
            args.push("-w");
        }
        let mut paths: Vec<&str> = vec![];
        match what {
            Diffed::Work { path, .. } => paths.push(path),
            Diffed::Staged { path, old } => {
                args.push("--cached");
                paths.push(path);
                paths.extend(old.as_deref());
            }
            Diffed::New { path } => {
                // git says 1 when there is a difference, so ask for the output only
                let out = self.command(&["diff", "--no-color", "--no-ext-diff", "--no-index", "--", "/dev/null", path]).output();
                return out.map(|o| text(&o.stdout)).unwrap_or_default();
            }
            Diffed::Commits { from, to, path, old } => {
                match from {
                    Some(f) => args.push(f),
                    None => args.push("4b825dc642cb6eb9a060e54bf8d69288fbee4904"), // the empty tree
                }
                if !to.is_empty() {
                    args.push(to);
                }
                paths.extend(path.as_deref());
                paths.extend(old.as_deref());
            }
        }
        args.push("--");
        args.extend(paths);
        self.read(&args).unwrap_or_else(|e| e)
    }

    pub fn blame(&self, path: &str, at: Option<&str>) -> Result<Blame, String> {
        let mut args = vec!["blame", "--porcelain"];
        args.extend(at);
        args.extend(["--", path]);
        Ok(parse_blame(&self.read(&args)?))
    }

    /// Ahead and behind the default branch, for the branches view. Needs git 2.41.
    pub fn versus(&self, trunk: &str) -> HashMap<String, (u32, u32)> {
        let format = format!("--format=%(refname)%1f%(ahead-behind:{trunk})");
        let out = self.read(&["for-each-ref", &format, "refs/heads", "refs/remotes"]).unwrap_or_default();
        out.lines()
            .filter_map(|l| {
                let (name, counts) = l.split_once(SEP)?;
                let (a, b) = counts.split_once(' ')?;
                Some((name.to_string(), (a.parse().ok()?, b.parse().ok()?)))
            })
            .collect()
    }

    pub fn web(&self, remote: &str) -> Option<String> {
        web_address(&self.line(&["remote", "get-url", remote]))
    }

    /// Open pull requests, if the GitHub tool `gh` is there and signed in.
    pub fn pulls(&self) -> Vec<Pull> {
        let query = ".[] | [.number, .title, .headRefName, .author.login, .url, .isDraft, .isCrossRepository] | map(tostring | gsub(\"[\\u001f\\n]\"; \" \")) | join(\"\\u001f\")";
        let out = Command::new("gh").current_dir(&self.root).args(["pr", "list", "--limit", "60", "--json", "number,title,headRefName,author,url,isDraft,isCrossRepository", "--jq", query]).env("GH_PROMPT_DISABLED", "1").stdin(Stdio::null()).output();
        let Ok(out) = out else { return vec![] };
        text(&out.stdout)
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split(SEP).collect();
                (f.len() == 7).then(|| Pull { number: f[0].parse().unwrap_or(0), title: f[1].into(), branch: f[2].into(), author: f[3].into(), url: f[4].into(), draft: f[5] == "true", fork: f[6] == "true" })
            })
            .collect()
    }
}

impl Refs {
    /// The default branch, by a name that exists here.
    pub fn trunk(&self) -> String {
        if self.local.iter().any(|b| b.name == self.default) {
            return self.default.clone();
        }
        self.remote.iter().find(|b| b.name == self.default && b.here).map(|b| b.refname()).unwrap_or_else(|| "HEAD".into())
    }

    /// Adds what the server said: branches that are not here, and those that are gone there.
    pub fn add_server(&mut self, remote: &str, names: &[(String, String)]) {
        self.remote.retain(|b| b.here || b.remote.as_deref() != Some(remote));
        let known: Vec<String> = self.remote.iter().filter(|b| b.remote.as_deref() == Some(remote)).map(|b| b.name.clone()).collect();
        for b in self.remote.iter_mut().filter(|b| b.remote.as_deref() == Some(remote)) {
            b.stale = !names.iter().any(|(_, n)| *n == b.name);
        }
        for (id, name) in names.iter().filter(|(_, n)| !known.contains(n)) {
            self.remote.push(Branch { name: name.clone(), remote: Some(remote.into()), id: id.clone(), ..Default::default() });
        }
        let default = self.default.clone();
        self.remote.sort_by(|a, b| (&a.remote, a.name != default, !a.here, std::cmp::Reverse(a.time), &a.name).cmp(&(&b.remote, b.name != default, !b.here, std::cmp::Reverse(b.time), &b.name)));
    }
}

/// What to compare in a diff.
#[derive(Clone, PartialEq, Debug)]
pub enum Diffed {
    Work { path: String, conflict: bool },
    Staged { path: String, old: Option<String> },
    New { path: String },
    Commits { from: Option<String>, to: String, path: Option<String>, old: Option<String> },
}

/// The branches with their ids, and the name of the default one.
pub fn parse_ls_remote(out: &str) -> (Vec<(String, String)>, Option<String>) {
    let (mut names, mut default) = (vec![], None);
    for line in out.lines() {
        if let Some((what, name)) = line.split_once('\t') {
            if let Some(head) = what.strip_prefix("ref: refs/heads/") {
                if name == "HEAD" {
                    default = Some(head.trim().to_string());
                }
            } else if let Some(branch) = name.strip_prefix("refs/heads/") {
                names.push((what.to_string(), branch.to_string()));
            }
        }
    }
    (names, default)
}

pub fn parse_status(out: &str) -> Status {
    let mut s = Status::default();
    let mut parts = out.split('\0');
    while let Some(p) = parts.next() {
        let mut add = |x: char, y: char, path: &str, old: Option<String>| {
            if x != '.' {
                s.staged.push(Change { path: path.into(), old: if x == 'R' { old.clone() } else { None }, kind: x, staged: true, conflict: false });
            }
            if y != '.' {
                s.work.push(Change { path: path.into(), old: if y == 'R' { old } else { None }, kind: y, staged: false, conflict: false });
            }
        };
        let xy = |p: &str| (p.as_bytes()[2] as char, p.as_bytes()[3] as char);
        match p.chars().next() {
            Some('1') => {
                if let Some(path) = p.splitn(9, ' ').nth(8) {
                    let (x, y) = xy(p);
                    add(x, y, path, None);
                }
            }
            Some('2') => {
                let old = parts.next().map(String::from);
                if let Some(path) = p.splitn(10, ' ').nth(9) {
                    let (x, y) = xy(p);
                    add(x, y, path, old);
                }
            }
            Some('u') => {
                if let Some(path) = p.splitn(11, ' ').nth(10) {
                    s.work.push(Change { path: path.into(), old: None, kind: 'U', staged: false, conflict: true });
                }
            }
            Some('?') => s.work.push(Change { path: p[2..].into(), old: None, kind: '?', staged: false, conflict: false }),
            _ => {}
        }
    }
    s.work.sort_by(|a, b| (!a.conflict, &a.path).cmp(&(!b.conflict, &b.path)));
    s
}

fn parse_files(names: &str, numbers: &str) -> Vec<FileStat> {
    let mut files = vec![];
    let mut parts = names.split('\0');
    while let Some(kind) = parts.next().filter(|k| !k.is_empty()) {
        let kind = kind.chars().next().unwrap_or('M');
        let Some(first) = parts.next() else { break };
        if kind == 'R' || kind == 'C' {
            let Some(second) = parts.next() else { break };
            files.push(FileStat { path: second.into(), old: Some(first.into()), kind, ..Default::default() });
        } else {
            files.push(FileStat { path: first.into(), kind, ..Default::default() });
        }
    }
    let mut parts = numbers.split('\0');
    while let Some(line) = parts.next().filter(|k| !k.is_empty()) {
        let f: Vec<&str> = line.splitn(3, '\t').collect();
        if f.len() < 3 {
            break;
        }
        let path = if f[2].is_empty() {
            parts.next(); // the old name
            parts.next().unwrap_or("")
        } else {
            f[2]
        };
        if let Some(file) = files.iter_mut().find(|x| x.path == path) {
            file.binary = f[0] == "-";
            file.add = f[0].parse().unwrap_or(0);
            file.del = f[1].parse().unwrap_or(0);
        }
    }
    files
}

fn parse_blame(out: &str) -> Blame {
    let mut blame = Blame::default();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut at = 0;
    for line in out.lines() {
        if let Some(code) = line.strip_prefix('\t') {
            blame.lines.push(BlameLine { commit: at, text: code.to_string() });
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if key.len() >= 40 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
            at = *index.entry(key.to_string()).or_insert_with(|| {
                blame.commits.push(BlameCommit { id: key.into(), ..Default::default() });
                blame.commits.len() - 1
            });
            continue;
        }
        let c = &mut blame.commits[at];
        match key {
            "author" => c.author = value.into(),
            "author-time" => c.time = value.parse().unwrap_or(0),
            "summary" => c.subject = value.into(),
            "previous" => c.previous = value.split_once(' ').map(|(a, b)| (a.into(), b.into())),
            _ => {}
        }
    }
    blame
}

/// git@github.com:a/b.git and friends, as something a browser opens.
pub fn web_address(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let rest = if let Some(r) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) {
        r.split_once('@').map(|(_, r)| r).unwrap_or(r).to_string()
    } else if let Some(r) = url.strip_prefix("ssh://") {
        let r = r.split_once('@').map(|(_, r)| r).unwrap_or(r);
        let (host, path) = r.split_once('/')?;
        format!("{}/{path}", host.split(':').next()?)
    } else if !url.starts_with('/') && !url.starts_with('.') {
        let (host, path) = url.split_once(':')?;
        format!("{}/{path}", host.split_once('@').map(|(_, h)| h).unwrap_or(host))
    } else {
        return None;
    };
    rest.contains('/').then(|| format!("https://{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_of_every_kind() {
        let out = "1 .M N... 100644 100644 100644 aaa bbb src/a file.rs\x001 M. N... 100644 100644 100644 aaa bbb b.rs\x002 R. N... 100644 100644 100644 aaa bbb R100 new.rs\x00old.rs\x00u UU N... 100644 100644 100644 100644 a b c both.rs\x00? wild.txt\x00";
        let s = parse_status(out);
        assert_eq!(s.staged.len(), 2);
        assert_eq!(s.staged[1].old.as_deref(), Some("old.rs"));
        assert_eq!(s.work.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["both.rs", "src/a file.rs", "wild.txt"]);
        assert_eq!((s.conflicts(), s.total()), (1, 5));
    }

    #[test]
    fn names_from_the_server() {
        let (names, default) = parse_ls_remote("ref: refs/heads/main\tHEAD\nabc\tHEAD\nabc\trefs/heads/main\ndef\trefs/heads/feature/x\n");
        assert_eq!(default.as_deref(), Some("main"));
        assert_eq!(names[1], ("def".to_string(), "feature/x".to_string()));
        let mut refs = Refs { default: "main".into(), remote: vec![Branch { name: "main".into(), remote: Some("origin".into()), here: true, ..Default::default() }, Branch { name: "old".into(), remote: Some("origin".into()), here: true, ..Default::default() }], ..Default::default() };
        refs.add_server("origin", &names);
        refs.add_server("origin", &names); // twice makes no difference
        let seen: Vec<_> = refs.remote.iter().map(|b| (b.name.as_str(), b.here, b.stale)).collect();
        assert_eq!(seen, [("main", true, false), ("old", true, true), ("feature/x", false, false)]);
    }

    #[test]
    fn addresses() {
        for from in ["git@github.com:a/b.git", "https://github.com/a/b", "https://user:secret@github.com/a/b.git", "ssh://git@github.com:22/a/b.git", "github.com:a/b"] {
            assert_eq!(web_address(from).as_deref(), Some("https://github.com/a/b"), "{from}");
        }
        assert_eq!(web_address("/srv/git/b.git"), None);
        assert_eq!(web_address("../b"), None);
    }

    #[test]
    fn renamed_files() {
        let files = parse_files("M\0a.rs\0R090\0old.rs\0new.rs\0A\0pic.png\0", "3\t1\ta.rs\x002\t2\t\0old.rs\0new.rs\0-\t-\tpic.png\0");
        assert_eq!(files.len(), 3);
        assert_eq!((files[1].path.as_str(), files[1].add, files[1].old.as_deref()), ("new.rs", 2, Some("old.rs")));
        assert!(files[2].binary);
    }
}
