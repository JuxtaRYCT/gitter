//! Changes to the repository: a list of steps, done one after another away from the screen,
//! and what it takes to undo them.

use crate::git::Repo;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub enum Step {
    Git { args: Vec<String>, input: Option<Vec<u8>>, env: Vec<(String, String)>, may_fail: bool },
    /// Put a file back from an object git has kept.
    Write { blob: String, path: PathBuf, exec: bool },
    Remove(PathBuf),
}

pub fn git<S: Into<String>>(args: impl IntoIterator<Item = S>) -> Step {
    Step::Git { args: args.into_iter().map(Into::into).collect(), input: None, env: vec![], may_fail: false }
}
impl Step {
    pub fn input(mut self, data: impl Into<Vec<u8>>) -> Step {
        if let Step::Git { input, .. } = &mut self {
            *input = Some(data.into());
        }
        self
    }
    pub fn env(mut self, key: &str, value: impl Into<String>) -> Step {
        if let Step::Git { env, .. } = &mut self {
            env.push((key.into(), value.into()));
        }
        self
    }
    pub fn or_not(mut self) -> Step {
        if let Step::Git { may_fail, .. } = &mut self {
            *may_fail = true;
        }
        self
    }
    fn words(&self) -> String {
        match self {
            Step::Git { args, .. } => format!("git {}", args.iter().map(|a| if a.contains(' ') || a.is_empty() { format!("'{a}'") } else { a.clone() }).collect::<Vec<_>>().join(" ")),
            Step::Write { path, .. } => format!("(put back {})", path.display()),
            Step::Remove(path) => format!("(delete {})", path.display()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Back {
    /// Nothing to undo.
    None,
    /// The branch goes back, and the changes stay as staged ones: for commits.
    Soft,
    /// The branch goes back, changes that are not committed stay: for merges, pulls, rebases.
    Keep,
    /// The same, but back to this commit: a rebase has moved a few times before it ends.
    To(String),
    /// To the branch that was open before.
    Switch,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Other,
    Push { branch: Option<String> },
    Pull,
    Switch { steps: usize },
    /// A merge or rebase with conflicts ends, one way or the other.
    Ending,
}

#[derive(Clone, Debug)]
pub struct Op {
    pub title: String,
    pub steps: Vec<Step>,
    pub back: Back,
    /// Steps that undo it, when they are known in advance.
    pub undo: Vec<Step>,
    /// Take a copy of files that are about to lose changes.
    pub save: Vec<String>,
    pub save_all: bool,
    pub kind: Kind,
    /// Select this commit or branch afterwards.
    pub show: Option<String>,
    pub quiet: bool,
}

impl Op {
    pub fn new(title: impl Into<String>, steps: Vec<Step>) -> Op {
        Op { title: title.into(), steps, back: Back::None, undo: vec![], save: vec![], save_all: false, kind: Kind::Other, show: None, quiet: false }
    }
    pub fn back(mut self, back: Back) -> Op {
        self.back = back;
        self
    }
    pub fn undo(mut self, steps: Vec<Step>) -> Op {
        self.undo = steps;
        self
    }
    pub fn save(mut self, paths: Vec<String>) -> Op {
        self.save = paths;
        self
    }
    pub fn kind(mut self, kind: Kind) -> Op {
        self.kind = kind;
        self
    }
    pub fn show(mut self, what: impl Into<String>) -> Op {
        self.show = Some(what.into());
        self
    }
    pub fn quiet(mut self) -> Op {
        self.quiet = true;
        self
    }
}

#[derive(Clone, Debug)]
pub struct Undo {
    pub title: String,
    pub steps: Vec<Step>,
    /// Only when the branch is still where the change left it.
    pub head: Option<String>,
    /// How the change left the files that undoing it writes over.
    pub files: Vec<(PathBuf, Option<u64>)>,
}
impl Undo {
    /// A file that somebody has worked on since. Undoing would lose that work.
    pub fn touched(&self) -> Option<&PathBuf> {
        self.files.iter().find(|(path, then)| fingerprint(path) != *then).map(|f| &f.0)
    }
}
fn fingerprint(path: &PathBuf) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    std::fs::read(path).ok()?.hash(&mut h);
    Some(h.finish())
}

pub struct Outcome {
    pub said: Result<String, String>,
    pub undo: Option<Undo>,
    pub log: Vec<String>,
}

fn head(repo: &Repo) -> (String, String) {
    let id = repo.read(&["rev-parse", "--verify", "-q", "HEAD"]).unwrap_or_default().trim().to_string();
    let branch = repo.read(&["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_default().trim().to_string();
    (id, branch)
}

/// Copies of files with changes that are about to go: the steps that bring them back.
fn save(repo: &Repo, op: &Op) -> Vec<Step> {
    let mut back = vec![];
    if op.save_all {
        if let Ok(id) = repo.read(&["stash", "create"]) {
            if !id.trim().is_empty() {
                back.push(git(["stash", "apply", "--index", id.trim()]));
            }
        }
        return back;
    }
    for path in &op.save {
        let full = repo.root.join(path);
        match std::fs::symlink_metadata(&full) {
            Ok(m) if m.is_file() && m.len() < 100 << 20 => {
                if let Ok(blob) = repo.read(&["hash-object", "-w", "--no-filters", "--", path]) {
                    #[cfg(unix)]
                    let exec = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
                    #[cfg(not(unix))]
                    let exec = false;
                    back.push(Step::Write { blob: blob.trim().into(), path: full, exec });
                }
            }
            Ok(_) => {}
            Err(_) => back.push(Step::Remove(full)), // it was deleted, and deleting it again undoes this
        }
    }
    back
}

pub fn perform(repo: &Repo, op: &Op) -> Outcome {
    let before = head(repo);
    let mut undo = if op.save.is_empty() && !op.save_all { vec![] } else { save(repo, op) };
    let mut log = vec![];
    let mut said = String::new();
    for step in &op.steps {
        let result = match step {
            Step::Git { args, input, env, may_fail } => match repo.run(args, input.as_deref(), env) {
                Err(_) if *may_fail => Ok(String::new()),
                other => other,
            },
            Step::Write { blob, path, exec } => put_back(repo, blob, path, *exec),
            Step::Remove(path) => std::fs::remove_file(path).map(|_| String::new()).map_err(|e| format!("{}: {e}", path.display())),
        };
        log.push(format!("{} {}", if result.is_ok() { "✓" } else { "✕" }, step.words()));
        match result {
            Ok(s) => said = s,
            Err(e) => {
                log.extend(e.lines().take(30).map(|l| format!("    {l}")));
                return Outcome { said: Err(if e.is_empty() { format!("{} did not work, and gave no reason", step.words()) } else { e }), undo: None, log };
            }
        }
    }
    let after = head(repo);
    let moved = before.0 != after.0;
    let mut need = None;
    match op.back {
        Back::Soft if moved && !before.0.is_empty() => {
            undo.insert(0, git(["reset", "--soft", &before.0]));
            need = Some(after.0);
        }
        Back::Soft if moved => {
            undo.insert(0, git(["update-ref", "-d", "HEAD"])); // it was the first one
            need = Some(after.0);
        }
        Back::Keep if moved => {
            undo.insert(0, git(["reset", "--keep", &before.0]));
            need = Some(after.0);
        }
        Back::To(ref start) if moved => {
            undo.insert(0, git(["reset", "--keep", start]));
            need = Some(after.0);
        }
        Back::Switch if before != after => {
            undo.insert(0, if before.1.is_empty() { git(["switch", "--detach", &before.0]) } else { git(["switch", &before.1]) });
        }
        _ => {}
    }
    let files = undo.iter().filter_map(|s| match s {
        Step::Write { path, .. } | Step::Remove(path) => Some((path.clone(), fingerprint(path))),
        _ => None,
    });
    let files = files.collect();
    undo.extend(op.undo.iter().cloned());
    Outcome { said: Ok(said), undo: (!undo.is_empty()).then(|| Undo { title: op.title.clone(), steps: undo, head: need, files }), log }
}

fn put_back(repo: &Repo, blob: &str, path: &PathBuf, exec: bool) -> Result<String, String> {
    let out = repo.command(&["cat-file", "blob", blob]).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("{} is no longer kept by git", path.display()));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, &out.stdout).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(unix)]
    if exec {
        let _ = std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755));
    }
    #[cfg(not(unix))]
    let _ = exec;
    Ok(String::new())
}

/// Whether git failed because it wanted to ask for a password or a yes.
pub fn wants_to_ask(error: &str) -> bool {
    ["could not read Username", "could not read Password", "terminal prompts disabled", "Permission denied (publickey", "Host key verification failed", "Authentication failed", "gpg failed to sign", "Inappropriate ioctl"].iter().any(|s| error.contains(s))
}
