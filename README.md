# gitter

Git in the terminal, drawn. A graph of your history, what you changed, who wrote each line, and
**every branch there is, including the ones your clone does not have**.

![Branches that are only on the server, next to the graph](docs/branches.png)

## All branches, always

If you clone with `--single-branch` or `--depth 1`, git knows about one branch. The others exist, but
nothing tells you, so you open the website to look up a name.

gitter asks the server for the names of all branches when it starts. That is one small question, and no
code is downloaded. Branches you don't have are shown with an arrow. Then:

- `enter` downloads one to look at its commits,
- `space` downloads it and switches to it,
- `g` gets it as a local branch and stays where you are.

Only that branch is downloaded, a shallow clone stays shallow, and from then on `git pull` and
`git fetch` know the branch as well. Outside of the interface:

```sh
gitter list                  # every branch, also in pipes; --json for scripts
gitter get feature/charts    # get it and switch to it; --stay to only get it
```

## Install

```sh
cargo install --git https://github.com/JuxtaRYCT/gitter
```

Or take a program for macOS, Linux or Windows from the releases page. gitter uses the `git` you have
(2.31 or newer; the ahead and behind bars
need 2.41), so your settings, keys and hooks work as they always do. If
[gh](https://cli.github.com) is installed, open pull requests are shown too.

Then run `gitter` in a repository.

## What is in it

**Graph** (`1`). Branches, stashes, worktrees and tags on the left, the history in the middle, the
selected commit on the right.

![The graph](docs/graph.png)

- Switch, create, rename, delete, merge and rebase branches. Drag one branch onto another to merge or
  rebase it.
- Cherry-pick, revert, reset, tag, change a message, put staged changes into an older commit.
- `i` rearranges commits: join, drop, reorder, reword.
- `=` compares anything with where you are, `b` shows the history of one branch only.
- `/` searches: words, `@author`, `file:name`, `code:text`.
- `h` is the history of a file, `B` shows who wrote each line, from old (blue) to new (pink).
  `space` there goes back to before a change.

**Changes** (`2`). Stage files, parts or single lines, and commit.

![Staging lines](docs/changes.png)

- Changed words are marked inside of lines.
- Conflicts are listed first: `[` takes yours, `]` takes theirs, `ctrl+n` goes on.
- An unfinished message is still there when you come back.

**Branches** (`3`). All of them in a table: last commit, how far ahead and behind, merged or not, gone
from the server or not. `D` cleans up the ones that are done.

![All branches in a table](docs/table.png)

**Pulse** (`4`). A year of the project: calendar, people, hours, and the files that change most.

**Undo.** `z` takes back the last thing gitter did: a commit, a merge, a rebase, a reset, a deleted
branch, even changes you threw away. It says so if something cannot be undone, and asks before it writes
over newer work. What you pushed stays pushed.

Everything works with the mouse: click, double-click, scroll, right-click for a menu. `?` lists all
commands with their keys and can be searched, `m` shows what can be done with the selected thing, and
the log of every git command gitter ran is behind `` ` ``.

## Commands

| | |
|---|---|
| `gitter` | the graph |
| `gitter changes`, `branches`, `pulse` | start in that view |
| `gitter log <file>` | the history of a file |
| `gitter blame <file>[:line]` | who wrote each line |
| `gitter search <words>` | find commits |
| `gitter list [--json]` | print all branches |
| `gitter get <branch> [--stay]` | get a branch from the server |
| `-C <folder>` | start in another folder |

## Settings

`~/.config/gitter/config`, all optional. Each can also be set for one run, like `GITTER_THEME=light`.

```ini
theme = bluehour          # bluehour, light, or terminal (the 16 colors of your terminal)
icons = plain             # nerd, if your font is a Nerd Font (as in the pictures)
animation = on
mouse = on
check_server = on         # ask for the names of all branches when gitter starts
pull_requests = on        # list open pull requests, if gh is installed
```

## In Neovim

Inside a Neovim terminal, `e` opens files in that same Neovim. `gitter --embed changes` and
`gitter --embed graph` fit into narrow or low windows, for panels. Two functions and one event connect
it further:

```lua
function _G.GitterOpen(path, line) end  -- how a file is opened
function _G.GitterDiff(path) end        -- how a changed file is compared
vim.api.nvim_create_autocmd("User", { pattern = "GitterDone", callback = function() end }) -- it did something
```

## Light on the machine

One program of about 1 MB. In a history of 55,000 commits it draws the graph in a tenth of a second and
takes 10 MB of memory. History is read as you scroll. When nothing happens it does nothing: changes are
reported by the system instead of being looked for. (On Linux only the repository itself is watched; files
are looked at again when the window gets the focus, or with `r`.)

## Building

```sh
cargo test
sh tests/make.sh /tmp/try    # a sample server with clones of it, to play with
cargo run -- -C /tmp/try/single
```

MIT license.
