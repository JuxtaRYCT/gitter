//! Every command of gitter: its key, its name, and where it can be used. The help, the menus,
//! the hints at the bottom and the keyboard all read this one list.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ctx {
    Local,
    Remote,
    Tag,
    Stash,
    Pull,
    Tree,
    Commit,
    Wip,
    Change,
    CommitFile,
    WorkDiff,
    ReadDiff,
    Blame,
}
use Ctx::*;

#[derive(Clone, Copy, PartialEq, Debug)]
#[rustfmt::skip]
pub enum Cmd {
    // Everywhere
    Quit, Help, Menu, ViewGraph, ViewChanges, ViewBranches, ViewPulse, Next, Previous, Find, Fetch, Pull, Push, Commit, Undo, Refresh, Log, Git, Web, Bigger,
    // Branches
    Enter, Switch, Get, GetAll, NewBranch, Rename, Delete, Merge, Rebase, Compare, Upstream, PushBranch, PullRequest, Worktree, Clean, Forward, Copy, Only,
    // Commits
    Tag, Pick, Revert, Reset, Interactive, Reword, Fixup,
    // Stashes
    Apply, Pop,
    // Changes
    Stage, StageAll, Discard, Edit, History, BlameFile, Ignore, Stash, Amend, Editor, Ours, Theirs, Continue, Abort, Skip,
    // Diffs
    Mark, NextHunk, PreviousHunk, Spaces, More, Less, Restore, Older,
}

pub struct Entry {
    pub cmd: Cmd,
    pub key: &'static str,
    pub title: &'static str,
    /// Empty: everywhere.
    pub ctx: &'static [Ctx],
    /// Shown at the bottom of the screen.
    pub hint: &'static str,
}

const fn e(cmd: Cmd, key: &'static str, title: &'static str, ctx: &'static [Ctx], hint: &'static str) -> Entry {
    Entry { cmd, key, title, ctx, hint }
}

#[rustfmt::skip]
pub const KEYS: &[Entry] = &[
    // Local and remote branches
    e(Cmd::Enter, "enter", "Show its commits", &[Local, Remote, Tag, Stash, Tree], "show"),
    e(Cmd::Switch, "space", "Switch to it", &[Local], "switch"),
    e(Cmd::Switch, "space", "Get it and switch to it", &[Remote], "get and switch"),
    e(Cmd::Get, "g", "Get it, and stay on this branch", &[Remote], "get"),
    e(Cmd::GetAll, "G", "Always get every branch of this remote", &[Remote], ""),
    e(Cmd::NewBranch, "n", "New branch from here", &[Local, Remote, Tag, Commit, Stash], "new branch"),
    e(Cmd::Merge, "M", "Merge it into the current branch", &[Local, Remote, Tag], "merge"),
    e(Cmd::Rebase, "e", "Rebase the current branch onto it", &[Local, Remote, Commit], ""),
    e(Cmd::Compare, "=", "Compare it with the current branch", &[Local, Remote, Tag, Commit], "compare"),
    e(Cmd::Forward, ">", "Bring it up to date without switching", &[Local], ""),
    e(Cmd::PushBranch, "u", "Push it", &[Local, Tag], ""),
    e(Cmd::Upstream, "U", "Choose the branch it follows", &[Local], ""),
    e(Cmd::PullRequest, "o", "Open it or a new pull request on the web", &[Local, Remote], ""),
    e(Cmd::Worktree, "w", "Open it in a folder of its own (worktree)", &[Local, Remote], ""),
    e(Cmd::Rename, "R", "Rename it", &[Local], ""),
    e(Cmd::Delete, "d", "Delete it", &[Local, Remote, Tag, Stash, Tree], "delete"),
    e(Cmd::Clean, "D", "Delete branches that are done", &[Local], "clean up"),
    e(Cmd::Only, "b", "Only its history, or everything again", &[Local, Remote, Commit], ""),
    // Pull requests
    e(Cmd::Switch, "space", "Check it out", &[Pull], "check out"),
    e(Cmd::Enter, "enter", "Show its commits", &[Pull], "show"),
    e(Cmd::PullRequest, "o", "Open it on the web", &[Pull], "web"),
    // Stashes
    e(Cmd::Apply, "space", "Apply it, and keep it", &[Stash], "apply"),
    e(Cmd::Pop, "g", "Apply it, and remove it from the list", &[Stash], "pop"),
    // Commits
    e(Cmd::Enter, "enter", "Its files", &[Commit], "files"),
    e(Cmd::Enter, "enter", "See and commit your changes", &[Wip], "changes"),
    e(Cmd::Switch, "space", "Go to this commit", &[Commit], "go to"),
    e(Cmd::Pick, "C", "Copy it onto the current branch (cherry-pick)", &[Commit], "cherry-pick"),
    e(Cmd::Revert, "V", "Undo it with a new commit (revert)", &[Commit], "revert"),
    e(Cmd::Reset, "X", "Move the current branch here (reset) …", &[Commit, Local, Remote, Tag], "reset"),
    e(Cmd::Interactive, "i", "Rearrange the commits from here up (interactive rebase)", &[Commit], "rearrange"),
    e(Cmd::Reword, "w", "Change its message", &[Commit], ""),
    e(Cmd::Fixup, "F", "Put the staged changes into it (fixup)", &[Commit], ""),
    e(Cmd::Tag, "t", "Tag it", &[Commit, Local], ""),
    // Files with changes
    e(Cmd::Stage, "space", "Stage or unstage", &[Change], "stage"),
    e(Cmd::Enter, "enter", "Its lines", &[Change], "lines"),
    e(Cmd::StageAll, "a", "Stage or unstage all", &[Change, Wip, WorkDiff], "all"),
    e(Cmd::Discard, "d", "Throw its changes away", &[Change], "discard"),
    e(Cmd::Edit, "e", "Open in the editor", &[Change, CommitFile, WorkDiff, ReadDiff, Blame], "edit"),
    e(Cmd::Stash, "s", "Put changes aside (stash) …", &[Change, Wip], "stash"),
    e(Cmd::Amend, "A", "Add to the last commit (amend)", &[Change, Wip], "amend"),
    e(Cmd::Editor, "E", "Commit with your editor", &[Change, Wip], ""),
    e(Cmd::Ignore, "i", "Never show it (.gitignore)", &[Change], ""),
    e(Cmd::Ours, "[", "Conflict: take ours", &[Change], ""),
    e(Cmd::Theirs, "]", "Conflict: take theirs", &[Change], ""),
    e(Cmd::History, "h", "History of this file", &[Change, CommitFile, WorkDiff, ReadDiff, Blame], "history"),
    e(Cmd::BlameFile, "B", "Who wrote each line (blame)", &[Change, CommitFile, WorkDiff, ReadDiff], "blame"),
    // Files of a commit
    e(Cmd::Enter, "enter", "Its diff", &[CommitFile], "diff"),
    e(Cmd::Restore, "R", "Bring back the file as it was then", &[CommitFile, ReadDiff], ""),
    // Diffs
    e(Cmd::Stage, "space", "Stage or unstage this part, or the marked lines", &[WorkDiff], "stage part"),
    e(Cmd::Mark, "v", "Mark lines", &[WorkDiff], "mark lines"),
    e(Cmd::Discard, "d", "Throw this part away", &[WorkDiff], "discard"),
    e(Cmd::NextHunk, "n", "Next part", &[WorkDiff, ReadDiff], "next"),
    e(Cmd::PreviousHunk, "N", "Previous part", &[WorkDiff, ReadDiff], ""),
    e(Cmd::Spaces, "W", "Hide changes of spaces only", &[WorkDiff, ReadDiff], ""),
    e(Cmd::More, "+", "More lines around", &[WorkDiff, ReadDiff], ""),
    e(Cmd::Less, "-", "Fewer lines around", &[WorkDiff, ReadDiff], ""),
    // Blame
    e(Cmd::Enter, "enter", "Go to this commit", &[Blame], "commit"),
    e(Cmd::Older, "space", "The file before this commit", &[Blame], "before this"),
    e(Cmd::Copy, "y", "Copy its name", &[Local, Remote, Tag, Stash, Pull, Tree, Change, CommitFile], ""),
    e(Cmd::Copy, "y", "Copy its id", &[Commit, Blame], ""),
    e(Cmd::Web, "o", "Open it on the web", &[Commit, CommitFile, Blame, Tag], ""),
    // Everywhere
    e(Cmd::Commit, "c", "Commit", &[], "commit"),
    e(Cmd::Pull, "p", "Pull", &[], "pull"),
    e(Cmd::Push, "P", "Push", &[], "push"),
    e(Cmd::Fetch, "f", "Fetch, and look for new branches", &[], "fetch"),
    e(Cmd::Undo, "z", "Undo the last thing gitter did", &[], "undo"),
    e(Cmd::Find, "/", "Search", &[], "search"),
    e(Cmd::Menu, "m", "Menu for what is selected", &[], "menu"),
    e(Cmd::Help, "?", "All commands", &[], ""),
    e(Cmd::ViewGraph, "1", "Graph", &[], ""),
    e(Cmd::ViewChanges, "2", "Changes", &[], ""),
    e(Cmd::ViewBranches, "3", "Branches", &[], ""),
    e(Cmd::ViewPulse, "4", "Pulse", &[], ""),
    e(Cmd::Next, "tab", "Next part of the screen", &[], ""),
    e(Cmd::Previous, "shift+tab", "Previous part of the screen", &[], ""),
    e(Cmd::Continue, "ctrl+n", "Go on with the merge or rebase", &[], ""),
    e(Cmd::Skip, "ctrl+s", "Leave this commit out of the rebase", &[], ""),
    e(Cmd::Abort, "ctrl+x", "Give up the merge or rebase", &[], ""),
    e(Cmd::Refresh, "r", "Look again", &[], ""),
    e(Cmd::Git, ":", "Run any git command", &[], ""),
    e(Cmd::Log, "`", "What gitter told git", &[], ""),
    e(Cmd::Web, "O", "The project on the web", &[], ""),
    e(Cmd::Bigger, "Z", "Only this part of the screen", &[], ""),
    e(Cmd::Quit, "q", "Quit", &[], ""),
];

pub fn find(key: &str, ctx: Option<Ctx>) -> Option<Cmd> {
    let here = |e: &&Entry| e.key == key && ctx.is_some_and(|c| e.ctx.contains(&c));
    KEYS.iter().find(here).or_else(|| KEYS.iter().find(|e| e.key == key && e.ctx.is_empty())).map(|e| e.cmd)
}

pub fn name(k: &KeyEvent) -> String {
    let base = match k.code {
        KeyCode::Char(' ') => "space".to_string(),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Esc => "esc".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::BackTab => return "shift+tab".into(),
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Delete => "delete".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::PageUp => "pageup".into(),
        KeyCode::PageDown => "pagedown".into(),
        KeyCode::F(n) => format!("f{n}"),
        _ => return String::new(),
    };
    let m = k.modifiers;
    let mut out = String::new();
    if m.contains(KeyModifiers::CONTROL) {
        out.push_str("ctrl+");
    }
    if m.contains(KeyModifiers::ALT) {
        out.push_str("alt+");
    }
    if m.contains(KeyModifiers::SHIFT) && base.chars().count() > 1 {
        out.push_str("shift+");
    }
    out + &base
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_key_twice_in_one_place() {
        for ctx in [Local, Remote, Tag, Stash, Pull, Tree, Commit, Wip, Change, CommitFile, WorkDiff, ReadDiff, Blame] {
            let mut keys: Vec<&str> = KEYS.iter().filter(|e| e.ctx.contains(&ctx)).map(|e| e.key).collect();
            let all = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), all, "{ctx:?}");
        }
        let mut keys: Vec<&str> = KEYS.iter().filter(|e| e.ctx.is_empty()).map(|e| e.key).collect();
        let all = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all);
        for used in ["j", "k", "g", "G", "l", "left", "right", "up", "down", "esc"] {
            assert!(!keys.contains(&used), "{used} moves around");
        }
    }
}
