#!/bin/sh
# Makes a server and clones of it, to try gitter on: tests/make.sh <empty folder>
#   server/   the repository on the "server", with branches, merges and tags
#   full/     a normal clone, with branches of its own and changes
#   single/   git clone --single-branch: knows only main
#   shallow/  git clone --depth 1: knows only main, and only its last commit
set -e
top=$1
mkdir -p "$top"
cd "$top"
[ -z "$(ls -A)" ] || { echo "$top is not empty" >&2; exit 1; }
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
now=$(date +%s)
who() { export GIT_AUTHOR_NAME="$1" GIT_AUTHOR_EMAIL="$2" GIT_COMMITTER_NAME="$1" GIT_COMMITTER_EMAIL="$2"; }
ada() { who "Ada Moreau" ada@example.com; }
kai() { who "Kai Lindqvist" kai@example.com; }
noor() { who "Noor Haddad" noor@example.com; }
hours=505
at() { hours=$((hours - $1)); GIT_AUTHOR_DATE="$((now - hours * 3600)) +0000"; GIT_COMMITTER_DATE=$GIT_AUTHOR_DATE; export GIT_AUTHOR_DATE GIT_COMMITTER_DATE; }
save() { at "$1"; git add -A; git commit -q -m "$2"; }
line() { mkdir -p "$(dirname "$1")"; echo "$2" >> "$1"; }

git init -q -b main server
cd server
git config receive.denyCurrentBranch ignore
ada
printf '# Tide\n\nTide tables for small harbours.\n' > README.md
printf 'export function height(t: number) {\n  const base = 2.4\n  return base + Math.sin(t)\n}\n' > height.ts
save 5 "Tide tables, first draft"
line src/harbour.ts 'export type Harbour = { name: string; offset: number }'
save 20 "feat: harbours with their offsets"
git tag v0.1.0
git switch -q -c feature/moon
kai; line src/moon.ts 'export const cycle = 29.53'; save 15 "feat(moon): length of the cycle"
line src/moon.ts 'export const phase = (d: number) => (d % cycle) / cycle'; save 9 "feat(moon): phase for a day"
git switch -q main
noor; line src/harbour.ts 'export const harbours: Harbour[] = []'; save 12 "refactor: list of harbours in one place"
git switch -q -c fix/dst
line src/time.ts 'export const local = (t: number) => t'; save 11 "fix: clocks that change in March"
git switch -q main
ada; at 14; git merge -q --no-ff -m "Merge branch 'feature/moon'" feature/moon
line README.md 'Works offline.'; save 25 "docs: works offline"
git tag -a v0.2.0 -m "Moon phases"
git switch -q -c feature/charts
kai; line src/chart.ts 'export function draw() {}'; save 22 "feat(charts): empty chart"
line src/chart.ts 'export const colors = ["#6ea8ff", "#ff6fb5"]'; save 16 "feat(charts): colors"
git switch -q main
ada; at 18; git merge -q --no-ff -m "Merge branch 'fix/dst'" fix/dst
git switch -q -c feature/alerts
noor; line src/alert.ts 'export const rules = []'; save 13 "feat(alerts): rules"
line src/alert.ts 'export const send = () => {}'; save 19 "feat(alerts): send them"
git switch -q -c experiment/wind HEAD~1
kai; line src/wind.ts 'export const knots = 0'; save 8 "try: wind over the tide"
git switch -q main
line src/harbour.ts '// sorted by name'; ada; save 21 "chore: sort harbours"
git switch -q -c release/0.3
line CHANGES.md '0.3: charts'; save 10 "docs: what is new in 0.3"
git switch -q -c docs/translations main
noor; line docs/fr.md 'Marées'; save 7 "docs: French"
git switch -q main
kai; line src/time.ts 'export const zone = "Europe/Paris"'; save 6 "feat: time zone of the harbour"
ada; line height.ts '// checked against Brest'; save 5 "test: heights against Brest"
cd ..

ada
at 1
git clone -q "file://$top/server" full
git clone -q --single-branch "file://$top/server" single
git clone -q --depth 1 "file://$top/server" shallow
cd full
git switch -q feature/alerts
git switch -q -c feature/widgets main
line src/widget.ts 'export const widget = {}'; save 20 "feat(widgets): a first widget"
line src/widget.ts 'export const size = "small"'; save 10 "feat(widgets): sizes"
git branch -q old/moon v0.2.0
printf 'export function height(t: number) {\n  const base = 2.6\n  return base + Math.sin(t)\n}\n// checked against Brest\n// and against Saint-Malo\n' > height.ts
line src/widget.ts 'export const theme = "night"'
git add src/widget.ts
line notes.txt 'ask about Jersey'
git stash push -q -m "idea: sunrise" -- height.ts
printf 'export function height(t: number) {\n  const base = 2.6\n  return base + Math.sin(t)\n}\n// checked against Brest\n// and against Saint-Malo\n' > height.ts
