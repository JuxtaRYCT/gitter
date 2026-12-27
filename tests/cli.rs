//! Runs the program itself against a server and clones made by tests/make.sh.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A folder of its own for each test, gone when the test is over.
struct Place(PathBuf);
impl Place {
    fn new(name: &str) -> Place {
        let dir = std::env::temp_dir().join(format!("gitter-test-{}-{name}", std::process::id()));
        let out = Command::new("sh").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/make.sh")).arg(&dir).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        Place(dir)
    }
    fn gitter(&self, clone: &str, args: &[&str]) -> Output {
        quiet(Command::new(env!("CARGO_BIN_EXE_gitter")).arg("-C").arg(self.0.join(clone)).args(args))
    }
    fn git(&self, clone: &str, args: &[&str]) -> String {
        let out = quiet(Command::new("git").arg("-C").arg(self.0.join(clone)).args(args));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn quiet(c: &mut Command) -> Output {
    c.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("XDG_CONFIG_HOME", "/nowhere").output().unwrap()
}
fn text(out: &Output) -> String {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).to_string()
}

const FAR: [&str; 7] = ["docs/translations", "experiment/wind", "feature/alerts", "feature/charts", "feature/moon", "fix/dst", "release/0.3"];

#[test]
fn shows_the_branches_that_a_clone_does_not_have() {
    let p = Place::new("names");
    for clone in ["single", "shallow"] {
        assert!(!p.git(clone, &["branch", "--all"]).contains("feature/moon"));
        let list = text(&p.gitter(clone, &["list"]));
        for name in FAR {
            let line = list.lines().find(|l| l.contains(&format!("origin/{name} "))).unwrap_or_else(|| panic!("{name} is missing in {clone}:\n{list}"));
            assert!(line.contains("only on the server"), "{line}");
        }
        // Looking is not getting: nothing was downloaded for that
        assert!(!p.git(clone, &["branch", "--all"]).contains("feature/moon"));
    }
    let full = text(&p.gitter("full", &["list"]));
    assert!(!full.contains("only on the server"), "{full}");
}

#[test]
fn gets_one_branch_and_tracks_it() {
    let p = Place::new("get");
    for clone in ["single", "shallow"] {
        text(&p.gitter(clone, &["get", "feature/charts"]));
        assert_eq!(p.git(clone, &["branch", "--show-current"]), "feature/charts");
        assert_eq!(p.git(clone, &["rev-parse", "--abbrev-ref", "@{upstream}"]), "origin/feature/charts");
        assert!(p.0.join(clone).join("src/chart.ts").exists());
        // Only that one, and git pull and git fetch know it from now on
        assert!(!p.git(clone, &["branch", "--all"]).contains("feature/moon"));
        assert!(p.git(clone, &["config", "--get-all", "remote.origin.fetch"]).contains("feature/charts"));
    }
    assert_eq!(p.git("shallow", &["rev-parse", "--is-shallow-repository"]), "true");
    text(&p.gitter("single", &["get", "docs/translations", "--stay"]));
    assert_eq!(p.git("single", &["branch", "--show-current"]), "feature/charts");
    assert!(p.git("single", &["branch"]).contains("docs/translations"));
}

#[test]
fn speaks_json() {
    let p = Place::new("json");
    let list = text(&p.gitter("single", &["list", "--json"]));
    assert!(list.trim_start().starts_with('[') && list.trim_end().ends_with(']'));
    let line = list.lines().find(|l| l.contains("\"fix/dst\"")).unwrap();
    assert!(line.contains("\"here\": false") && line.contains("\"remote\": \"origin\""), "{line}");
}

#[test]
fn says_what_is_wrong() {
    let p = Place::new("wrong");
    let out = p.gitter("single", &["get", "feature/chart"]);
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(!out.status.success() && said.contains("Did you mean: feature/charts"), "{said}");
    let outside = quiet(Command::new(env!("CARGO_BIN_EXE_gitter")).args(["-C", "/", "list"]));
    assert!(!outside.status.success() && String::from_utf8_lossy(&outside.stderr).contains("not in a git repository"));
    // Without its server a clone still shows what it has
    std::fs::rename(p.0.join("server"), Path::new(&p.0).join("gone")).unwrap();
    let out = p.gitter("single", &["list"]);
    assert!(text(&out).contains("origin/main") && String::from_utf8_lossy(&out.stderr).contains("origin does not answer"));
}
