//! gitter: git in the terminal, drawn.

mod app;
mod diff;
mod git;
mod graph;
mod history;
mod keys;
mod ops;
mod pulse;
mod text;
mod theme;
mod ui;

use app::{App, Msg, View};
use crossterm::event::{self, Event, KeyEventKind, KeyboardEnhancementFlags, MouseButton, MouseEventKind};
use crossterm::{execute, terminal};
use git::Repo;
use history::Scope;
use notify::Watcher;
use std::io::{IsTerminal, Write, stdout};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel, sync_channel};
use std::time::{Duration, Instant};
use theme::Settings;

const HELP: &str = "\
gitter — git in the terminal, drawn

  gitter                     the graph: branches on the left, history, and what is in a commit
  gitter changes             what you changed: stage, commit
  gitter branches            a table of all branches (in a pipe: plain lines)
  gitter pulse               a year of the project
  gitter log <file>          the history of a file
  gitter blame <file>[:line] who wrote each line
  gitter search <words>      find commits: words, @author, file:name, code:text

  gitter list [--json]       print every branch, also those your clone does not have
  gitter get <branch>        get a branch from the server and switch to it
        --stay               … without switching

  -C <folder>                start there
  --config                   where the settings are, and what can be set
  --version, --help

Inside, ? shows every command, m a menu for what is selected, and z undoes.
";

const CONFIG: &str = "\
theme = bluehour          # bluehour, light, or terminal (the 16 colors of your terminal)
icons = plain             # nerd, if your font is a Nerd Font
animation = on
mouse = on
check_server = on         # ask for the names of all branches when gitter starts
pull_requests = on        # list open pull requests, if gh is installed
";

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut at = std::env::current_dir().unwrap_or_default();
    let mut embed = None;
    let mut take = |flag: &str, value: bool| -> Option<String> {
        let i = args.iter().position(|a| a == flag)?;
        args.remove(i);
        if value && i < args.len() { Some(args.remove(i)) } else { Some(String::new()) }
    };
    if let Some(dir) = take("-C", true) {
        at = dir.into();
    }
    if let Some(what) = take("--embed", true) {
        embed = Some(what);
    }
    let json = take("--json", false).is_some();
    let stay = take("--stay", false).is_some();
    if take("--help", false).or_else(|| take("-h", false)).is_some() {
        return print!("{HELP}");
    }
    if take("--version", false).or_else(|| take("-V", false)).is_some() {
        return println!("gitter {}", env!("CARGO_PKG_VERSION"));
    }
    if take("--config", false).is_some() {
        println!("{}\n\n{CONFIG}", theme::config_path().map(|p| p.display().to_string()).unwrap_or_default());
        return;
    }
    let (set, wrong) = Settings::load();
    let repo = match Repo::find(&at) {
        Ok(r) => r,
        Err(e) => stop(&if e.contains("not a git repository") { "This folder is not in a git repository".to_string() } else { e }),
    };
    let word = args.first().cloned().or_else(|| embed.clone()).unwrap_or_default();
    let rest = args.get(1..).unwrap_or_default().join(" ");
    match word.as_str() {
        "list" => return list(&repo, &set, json),
        "branches" if !stdout().is_terminal() => return list(&repo, &set, json),
        "get" => return get(&repo, set, &rest, stay),
        "" | "graph" | "changes" | "branches" | "pulse" | "log" | "blame" | "search" => {}
        other => stop(&format!("gitter knows no “{other}”. gitter --help shows what it does.")),
    }
    if matches!(word.as_str(), "log" | "blame" | "search") && rest.is_empty() {
        stop(&format!("gitter {word} needs {}", if word == "search" { "words to look for" } else { "a file" }));
    }
    // Paths are meant from where you are, git wants them from the top
    let path = |p: &str| {
        let full = std::fs::canonicalize(at.join(p)).unwrap_or_else(|_| at.join(p));
        let root = std::fs::canonicalize(&repo.root).unwrap_or(repo.root.clone());
        full.strip_prefix(&root).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| p.to_string())
    };
    if !stdout().is_terminal() {
        stop("gitter draws on a terminal. For scripts there is: gitter list");
    }
    let (tx, rx) = channel();
    let mut app = App::new(repo.clone(), set, tx.clone(), embed);
    if let Some(w) = wrong.first() {
        app.say(format!("In the settings, this makes no sense: {w}"));
    }
    match word.as_str() {
        "changes" => app.set_view(View::Changes),
        "branches" => app.set_view(View::Branches),
        "pulse" => app.set_view(View::Pulse),
        "log" => app.scope = Scope::File(path(&rest)),
        "search" => app.scope = Scope::Search(rest.clone()),
        "blame" => {
            let (file, line) = rest.rsplit_once(':').and_then(|(f, l)| Some((f, l.parse().ok()?))).unwrap_or((&rest, 1));
            app.open_blame(path(file), None, line);
        }
        _ => {}
    }

    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        close(true);
        hook(info);
    }));
    app.start();
    open(app.set.mouse);

    // The next key is read only after the last one is done. So nobody else reads the
    // keyboard while git asks something in the terminal.
    let (ready, wait) = sync_channel::<()>(1);
    let keys = tx.clone();
    std::thread::spawn(move || {
        while let Ok(e) = event::read() {
            if keys.send(Msg::Term(e)).is_err() || wait.recv().is_err() {
                break;
            }
        }
    });
    let changed = Arc::new(AtomicU8::new(0));
    let _watcher = watch(&repo, tx.clone(), changed.clone());

    let mut screen = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(std::io::BufWriter::with_capacity(1 << 16, stdout()))).expect("a terminal");
    let mut dirty = true;
    loop {
        let next = app.tick();
        if dirty {
            let _ = execute!(stdout(), terminal::BeginSynchronizedUpdate);
            let _ = screen.draw(|f| ui::draw(&mut app, f));
            let _ = screen.backend_mut().flush();
            let _ = execute!(stdout(), terminal::EndSynchronizedUpdate);
        }
        // Wake up only for a reason: something moves, or something is due
        let frame = if app.set.animation && app.began.elapsed() < Duration::from_millis(320) && app.view == View::Graph {
            Some(Duration::from_millis(16))
        } else if !app.busy.is_empty() {
            Some(Duration::from_millis(80))
        } else {
            None
        };
        let due = next.map(|t| t.saturating_duration_since(Instant::now()));
        let first = match [frame, due].into_iter().flatten().min() {
            Some(d) => rx.recv_timeout(d),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let mut msg = match first {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let mut draws = msg.is_none();
        while let Some(m) = msg {
            draws |= match m {
                Msg::Term(e) => {
                    let draw = input(&mut app, e);
                    if let Some(args) = app.terminal.take() {
                        ask_in_terminal(&repo, &args, app.set.mouse);
                        app.refresh();
                        let _ = screen.clear();
                    }
                    if let Some((file, line)) = app.editor.take() {
                        edit(&repo, &file, line, app.set.mouse);
                        app.refresh();
                        let _ = screen.clear();
                    }
                    let _ = ready.try_send(());
                    draw
                }
                Msg::Files(_) => {
                    let what = changed.swap(0, Ordering::Relaxed);
                    app.message(Msg::Files(what & 2 != 0));
                    false
                }
                other => {
                    app.message(other);
                    true
                }
            };
            msg = rx.try_recv().ok();
        }
        dirty = draws;
        if app.quit {
            break;
        }
    }
    app.save_draft();
    close(app.set.mouse);
}

fn stop(text: &str) -> ! {
    eprintln!("{text}");
    std::process::exit(1);
}

fn open(mouse: bool) {
    let _ = terminal::enable_raw_mode();
    let mut o = stdout();
    let _ = execute!(o, terminal::EnterAlternateScreen, event::EnableBracketedPaste, event::EnableFocusChange, crossterm::cursor::Hide);
    if std::env::var("TERM_PROGRAM").as_deref() != Ok("Apple_Terminal") {
        let _ = execute!(o, event::PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
    }
    if mouse {
        let _ = execute!(o, event::EnableMouseCapture);
    }
}
fn close(mouse: bool) {
    let mut o = stdout();
    if mouse {
        let _ = execute!(o, event::DisableMouseCapture);
    }
    if std::env::var("TERM_PROGRAM").as_deref() != Ok("Apple_Terminal") {
        let _ = execute!(o, event::PopKeyboardEnhancementFlags);
    }
    let _ = execute!(o, event::DisableFocusChange, event::DisableBracketedPaste, terminal::LeaveAlternateScreen, crossterm::cursor::Show);
    let _ = terminal::disable_raw_mode();
}

/// Gives back whether the screen changes.
fn input(app: &mut App, e: Event) -> bool {
    match e {
        Event::Key(k) if k.kind != KeyEventKind::Release => {
            let name = keys::name(&k);
            if !name.is_empty() {
                app.key(&name);
            }
        }
        Event::Paste(text) => app.paste(&text),
        Event::FocusGained => app.focus_gained(),
        Event::Mouse(m) => {
            let (x, y) = (m.column, m.row);
            match m.kind {
                MouseEventKind::Moved | MouseEventKind::Drag(_) => return app.moved_mouse(x, y),
                MouseEventKind::ScrollDown => app.wheel(3, x, y),
                MouseEventKind::ScrollUp => app.wheel(-3, x, y),
                MouseEventKind::Down(MouseButton::Left) => app.press(x, y, false),
                MouseEventKind::Down(MouseButton::Right) => app.press(x, y, true),
                MouseEventKind::Up(_) => app.release(x, y),
                _ => return false,
            }
        }
        Event::Resize(..) => {}
        _ => return false,
    }
    true
}

fn ask_in_terminal(repo: &Repo, args: &[String], mouse: bool) {
    close(mouse);
    println!("\n$ git {}\n", args.join(" "));
    let ok = std::process::Command::new("git").current_dir(&repo.root).args(args).status().is_ok_and(|s| s.success());
    println!("\n{} Press enter to go back to gitter.", if ok { "Done." } else { "That did not work." });
    let _ = std::io::stdin().read_line(&mut String::new());
    open(mouse);
}
fn edit(repo: &Repo, file: &str, line: u32, mouse: bool) {
    let editor = repo.read(&["var", "GIT_EDITOR"]).unwrap_or_else(|_| "vi".into());
    let editor = editor.trim();
    let name = Path::new(editor.split_whitespace().next().unwrap_or("vi")).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // Most editors in a terminal understand +line. For the others the file is enough.
    let plus = ["vi", "vim", "nvim", "nano", "emacs", "emacsclient", "micro", "kak", "joe", "ne"].contains(&name.as_str());
    close(mouse);
    let mut c = std::process::Command::new("sh");
    c.current_dir(&repo.root).arg("-c").arg(format!("{editor} \"$@\"")).arg("sh");
    if plus {
        c.arg(format!("+{line}"));
    }
    let _ = c.arg(file).status();
    open(mouse);
}

/// Tells when files change, so that nothing has to be looked at again and again.
fn watch(repo: &Repo, tx: std::sync::mpsc::Sender<Msg>, changed: Arc<AtomicU8>) -> Option<notify::RecommendedWatcher> {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or(p.to_path_buf());
    let (root, dir, common) = (real(&repo.root), real(&repo.dir), real(&repo.common));
    let (d, c) = (dir.clone(), common.clone());
    let mut w = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
        let Ok(e) = e else { return };
        if matches!(e.kind, notify::EventKind::Access(_)) {
            return;
        }
        let mut what = 0;
        for p in &e.paths {
            let inside = p.strip_prefix(&d).or_else(|_| p.strip_prefix(&c));
            match inside {
                Ok(i) => {
                    let name = i.to_string_lossy();
                    if !(name.ends_with(".lock") || name.starts_with("objects") || name.starts_with("logs") || name.starts_with("gitter") || name.starts_with("GITTER") || name.is_empty()) {
                        what |= 2;
                    }
                }
                Err(_) => what |= 1,
            }
        }
        if what > 0 && changed.fetch_or(what, Ordering::Relaxed) == 0 {
            let _ = tx.send(Msg::Files(false));
        }
    })
    .ok()?;
    use notify::RecursiveMode::*;
    if cfg!(any(target_os = "macos", windows)) {
        w.watch(&root, Recursive).ok()?;
        if !dir.starts_with(&root) {
            let _ = w.watch(&dir, Recursive);
        }
        if !common.starts_with(&root) && !common.starts_with(&dir) {
            let _ = w.watch(&common, Recursive);
        }
    } else {
        // Linux would need a watch for every folder: only the repository, the rest when you come back
        let _ = w.watch(&dir, NonRecursive);
        let _ = w.watch(&common.join("refs"), Recursive);
        let _ = w.watch(&common, NonRecursive);
        let _ = w.watch(&root, NonRecursive);
    }
    Some(w)
}

// ---- For scripts and quick looks ----
fn all_branches(repo: &Repo, set: &Settings) -> (git::Refs, Vec<String>) {
    let mut refs = repo.refs();
    let mut errors = vec![];
    if set.server {
        let answers: Vec<_> = std::thread::scope(|s| {
            let jobs: Vec<_> = refs.remotes.iter().map(|r| (r.clone(), s.spawn(move || repo.server_branches(r)))).collect();
            jobs.into_iter().map(|(r, j)| (r, j.join().unwrap())).collect()
        });
        for (remote, answer) in answers {
            match answer {
                Ok((names, _)) => refs.add_server(&remote, &names),
                Err(e) => errors.push(format!("{remote} does not answer: {}", e.lines().next().unwrap_or(""))),
            }
        }
    }
    (refs, errors)
}

fn list(repo: &Repo, set: &Settings, json: bool) {
    let (refs, errors) = all_branches(repo, set);
    let color = stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let mut out = String::new();
    if json {
        let q = |s: &str| format!("\"{}\"", s.chars().flat_map(|c| if c == '"' || c == '\\' { vec!['\\', c] } else if (c as u32) < 32 { vec![' '] } else { vec![c] }).collect::<String>());
        let rows: Vec<String> = refs.local.iter().chain(&refs.remote).map(|b| format!("  {{\"name\": {}, \"remote\": {}, \"id\": {}, \"here\": {}, \"current\": {}, \"upstream\": {}, \"ahead\": {}, \"behind\": {}, \"merged\": {}, \"time\": {}}}", q(&b.name), b.remote.as_deref().map(q).unwrap_or("null".into()), q(&b.id), b.here, b.head, b.upstream.as_deref().map(q).unwrap_or("null".into()), b.ahead, b.behind, b.merged, b.time)).collect();
        out = format!("[\n{}\n]\n", rows.join(",\n"));
    } else {
        let paint = |s: &str, c: &str| if color { format!("\x1b[{c}m{s}\x1b[0m") } else { s.to_string() };
        let wide = refs.local.iter().chain(&refs.remote).map(|b| text::width(&b.refname())).max().unwrap_or(10).min(60);
        for b in refs.local.iter().chain(&refs.remote) {
            let name = b.refname();
            let pad = " ".repeat(wide.saturating_sub(text::width(&name)) + 2);
            let (mark, style) = if b.head { ("*", "1;35") } else if !b.here { ("↓", "2") } else if b.remote.is_some() { ("☁", "34") } else { (" ", "0") };
            let state = if !b.here {
                paint("only on the server", "35")
            } else {
                let mut s = format!("{:<5} {}", text::ago(b.time), paint(&text::cut(&b.subject, 60), "2"));
                if b.gone || b.stale {
                    s = format!("{} {s}", paint("gone on the server", "31"));
                }
                s
            };
            out += &format!("{mark} {}{pad}{state}\n", paint(&name, style));
        }
    }
    let _ = stdout().write_all(out.as_bytes()); // a closed pipe is no error
    for e in errors {
        eprintln!("{e}");
    }
}

fn get(repo: &Repo, set: Settings, name: &str, stay: bool) {
    if name.is_empty() {
        stop("Which branch? gitter list shows them all.");
    }
    let (refs, errors) = all_branches(repo, &set);
    let found: Vec<&git::Branch> = refs.remote.iter().filter(|b| b.name == name || b.refname() == name).collect();
    let b = found.iter().find(|b| b.remote.as_deref() == Some("origin")).or(found.first()).copied().cloned();
    let Some(b) = b else {
        for e in &errors {
            eprintln!("{e}");
        }
        let near: Vec<String> = refs.remote.iter().filter(|b| text::fuzzy(name, &b.name).is_some()).map(|b| b.name.clone()).take(8).collect();
        stop(&format!("There is no branch {name} on the server.{}", if near.is_empty() { String::new() } else { format!(" Did you mean: {}?", near.join(", ")) }));
    };
    let (tx, _rx) = channel();
    let mut app = App::new(repo.clone(), set, tx, None);
    app.refs = refs;
    let op = app.get(&b, !stay);
    let done = ops::perform(repo, &op);
    match done.said {
        Ok(_) => println!("{} {}", if stay { "Here now:" } else { "Switched to" }, b.name),
        Err(e) => stop(&e),
    }
}
