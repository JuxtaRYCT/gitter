//! Turns a list of commits into lines and curves: one row for each commit, two columns
//! for each lane. A lane is a line that waits for a certain commit to come.

/// One character of the graph and the number of its color.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cell {
    pub ch: char,
    pub color: u8,
}

#[derive(Clone)]
struct Lane {
    waits_for: Box<str>,
    color: u8,
    /// The lane kept free for the current branch, until its first commit comes.
    hidden: bool,
}

#[derive(Default, Clone)]
pub struct Graph {
    lanes: Vec<Option<Lane>>,
    next: u8,
}

pub struct Row {
    pub cells: Box<[Cell]>,
    /// The color of the lane the commit is on.
    pub color: u8,
}

pub const COLORS: u8 = 8;

impl Graph {
    /// The current branch gets the first lane and the first color, wherever it starts.
    /// With `open`, the line is already drawn above it, for changes that are not committed.
    pub fn new(head: Option<&str>, open: bool) -> Graph {
        let mut g = Graph::default();
        if let Some(head) = head {
            g.lanes.push(Some(Lane { waits_for: head.into(), color: 0, hidden: !open }));
            g.next = 1;
        }
        g
    }

    fn color(&mut self) -> u8 {
        let c = self.next;
        self.next = if self.next + 1 >= COLORS { 1 } else { self.next + 1 };
        c
    }

    fn free(&mut self, after: usize) -> usize {
        match (after..self.lanes.len()).find(|&i| self.lanes[i].is_none()) {
            Some(i) => i,
            None => {
                self.lanes.push(None);
                self.lanes.len() - 1
            }
        }
    }

    pub fn row(&mut self, id: &str, parents: &[Box<str>]) -> Row {
        let waiting: Vec<usize> = (0..self.lanes.len()).filter(|&i| self.lanes[i].as_ref().is_some_and(|l| &*l.waits_for == id)).collect();
        let mine = match waiting.first() {
            Some(&i) => i,
            None => {
                let i = self.free(0);
                let color = self.color();
                self.lanes[i] = Some(Lane { waits_for: id.into(), color, hidden: true });
                i
            }
        };
        let color = self.lanes[mine].as_ref().unwrap().color;

        // What is on each lane in this row: lines that pass, end here, or begin here
        let passing: Vec<Option<u8>> = self.lanes.iter().map(|l| l.as_ref().filter(|l| !l.hidden).map(|l| l.color)).collect();
        let ending: Vec<usize> = waiting.iter().copied().filter(|&i| i != mine).collect();
        let ends: Vec<(usize, u8)> = ending.iter().map(|&i| (i, self.lanes[i].as_ref().unwrap().color)).collect();
        for &i in &ending {
            self.lanes[i] = None;
        }
        self.lanes[mine] = parents.first().map(|p| Lane { waits_for: p.clone(), color, hidden: false });
        let mut joins: Vec<(usize, u8, bool)> = vec![]; // lane, color, whether it begins here
        for p in parents.iter().skip(1) {
            if let Some(i) = (0..self.lanes.len()).find(|&i| i != mine && self.lanes[i].as_ref().is_some_and(|l| l.waits_for == *p && !l.hidden)) {
                joins.push((i, self.lanes[i].as_ref().unwrap().color, false));
            } else {
                // Not in a lane that ends in this row: its curve would need the same place
                let i = (mine + 1..self.lanes.len()).find(|&i| self.lanes[i].is_none() && !ending.contains(&i)).unwrap_or_else(|| {
                    self.lanes.push(None);
                    self.lanes.len() - 1
                });
                let c = self.color();
                self.lanes[i] = Some(Lane { waits_for: p.clone(), color: c, hidden: false });
                joins.push((i, c, true));
            }
        }

        let width = passing.len().max(self.lanes.len());
        let mut cells = vec![Cell { ch: ' ', color: 0 }; width * 2];
        for (i, c) in passing.iter().enumerate() {
            if let Some(c) = c {
                cells[i * 2] = Cell { ch: '│', color: *c };
            }
        }
        // Far ones first, so that near ones draw their corner over the line
        let mut links: Vec<(usize, u8, u8)> = ends.iter().map(|&(i, c)| (i, c, 0)).chain(joins.iter().map(|&(i, c, new)| (i, c, if new { 1 } else { 2 }))).collect();
        links.sort_by_key(|&(i, _, _)| std::cmp::Reverse(i.abs_diff(mine)));
        for (i, c, kind) in links {
            let (from, to) = (i.min(mine) * 2, i.max(mine) * 2);
            for cell in &mut cells[from + 1..to] {
                *cell = match cell.ch {
                    '│' | '┼' => Cell { ch: '┼', color: cell.color },
                    _ => Cell { ch: '─', color: c },
                };
            }
            let right = i > mine;
            let ch = match (kind, right) {
                (0, true) => '╯',
                (0, false) => '╰',
                (1, true) => '╮',
                (1, false) => '╭',
                (_, true) => '┤',
                (_, false) => '├',
            };
            // On a line that goes on to a lane further out
            let ch = match (cells[i * 2].ch, ch) {
                ('─' | '┼', '╮' | '╭') => '┬',
                ('─' | '┼', '╯' | '╰') => '┴',
                ('─' | '┼', _) => '┼',
                _ => ch,
            };
            cells[i * 2] = Cell { ch, color: c };
        }
        cells[mine * 2] = Cell { ch: if parents.len() > 1 { '◉' } else { '●' }, color };
        while self.lanes.last().is_some_and(|l| l.is_none()) {
            self.lanes.pop();
        }
        while cells.last().is_some_and(|c| c.ch == ' ') {
            cells.pop();
        }
        Row { cells: cells.into(), color }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(head: Option<&str>, open: bool, commits: &[(&str, &[&str])]) -> Vec<String> {
        let mut g = Graph::new(head, open);
        commits
            .iter()
            .map(|(id, parents)| {
                let parents: Vec<Box<str>> = parents.iter().map(|p| (*p).into()).collect();
                g.row(id, &parents).cells.iter().map(|c| c.ch).collect()
            })
            .collect()
    }

    #[test]
    fn a_line() {
        assert_eq!(draw(Some("c"), false, &[("c", &["b"]), ("b", &["a"]), ("a", &[])]), ["●", "●", "●"]);
    }

    #[test]
    fn a_branch_and_its_merge() {
        let rows = draw(Some("m"), false, &[("m", &["b", "x"]), ("x", &["a"]), ("b", &["a"]), ("a", &[])]);
        assert_eq!(rows, ["◉─╮", "│ ●", "● │", "●─╯"]);
    }

    #[test]
    fn the_current_branch_keeps_the_first_lane() {
        // x is newer than the current commit b, and still goes to the right of it
        assert_eq!(draw(Some("b"), false, &[("x", &["a"]), ("b", &["a"]), ("a", &[])]), ["  ●", "● │", "●─╯"]);
        assert_eq!(draw(Some("b"), true, &[("x", &["a"]), ("b", &["a"]), ("a", &[])]), ["│ ●", "● │", "●─╯"]);
    }

    #[test]
    fn a_merge_across_another_line() {
        let rows = draw(Some("m"), false, &[("y", &["a"]), ("m", &["b", "x"]), ("x", &["a"]), ("b", &["a"]), ("a", &[])]);
        assert_eq!(rows, ["  ●", "◉─┼─╮", "│ │ ●", "● │ │", "●─┴─╯"]);
    }

    #[test]
    fn into_a_line_that_is_there() {
        let rows = draw(Some("n"), false, &[("x", &["a"]), ("n", &["m", "a"]), ("m", &["a"]), ("a", &[])]);
        assert_eq!(rows, ["  ●", "◉─┤", "● │", "●─╯"]);
    }

    #[test]
    fn three_parents_and_two_roots() {
        let rows = draw(Some("o"), false, &[("o", &["a", "b", "c"]), ("c", &[]), ("b", &["a"]), ("a", &[])]);
        assert_eq!(rows, ["◉─┬─╮", "│ │ ●", "│ ●", "●─╯"]);
    }
}
