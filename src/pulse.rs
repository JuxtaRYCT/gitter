//! A year of the project: a calendar, the people, and the hours they work.

use crate::git::Repo;
use crate::text::{day_number, now};
use std::collections::HashMap;

#[derive(Default, Clone)]
pub struct Pulse {
    /// Commits on each day, the last one is today. Always a whole number of weeks, Monday first.
    pub days: Vec<u32>,
    /// The day number of the first one.
    pub first: i64,
    pub people: Vec<(String, u32)>,
    pub hours: [u32; 24],
    pub weekdays: [u32; 7],
    pub total: u32,
    pub streak: u32,
    pub files: Vec<(String, u32)>,
}

pub fn read(repo: &Repo) -> Pulse {
    let (log, names, today) = std::thread::scope(|s| {
        let log = s.spawn(|| repo.read(&["log", "--branches", "--tags", "--remotes", "HEAD", "--no-merges", "--since=54 weeks ago", "--date=format-local:%Y %m %d %H", "--format=%ad%x1f%aN"]).unwrap_or_default());
        let names = s.spawn(|| repo.read(&["-c", "core.quotepath=off", "log", "--no-merges", "--since=90 days ago", "--max-count=3000", "--name-only", "--format="]).unwrap_or_default());
        // The date where you are, from git, because the standard library knows no time zones
        let today = s.spawn(|| repo.read(&["-c", "user.name=x", "-c", "user.email=x", "var", "GIT_COMMITTER_IDENT"]).unwrap_or_default());
        (log.join().unwrap(), names.join().unwrap(), today.join().unwrap())
    });
    let zone = today.trim().rsplit(' ').next().and_then(|z| z.parse::<i64>().ok()).unwrap_or(0);
    let shift = (zone / 100) * 3600 + (zone % 100) * 60;
    make(&log, &names, (now() + shift).div_euclid(86400))
}

fn make(log: &str, names: &str, today: i64) -> Pulse {
    let weekday = (today + 3).rem_euclid(7); // 1970 began on a Thursday
    let first = today - weekday - 52 * 7;
    let mut p = Pulse { days: vec![0; (today - first + 1) as usize], first, ..Default::default() };
    let mut people: HashMap<&str, u32> = HashMap::new();
    for line in log.lines() {
        let Some((date, name)) = line.split_once('\u{1f}') else { continue };
        let n: Vec<i64> = date.split(' ').filter_map(|x| x.parse().ok()).collect();
        if n.len() < 4 {
            continue;
        }
        let day = day_number(n[0], n[1], n[2]);
        if day < first || day > today {
            continue;
        }
        p.days[(day - first) as usize] += 1;
        p.hours[(n[3] as usize).min(23)] += 1;
        p.weekdays[(day + 3).rem_euclid(7) as usize] += 1;
        p.total += 1;
        *people.entry(name).or_default() += 1;
    }
    p.people = people.into_iter().map(|(n, c)| (n.to_string(), c)).collect();
    p.people.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    // Days in a row, and today may still come
    p.streak = p.days.iter().rev().skip(usize::from(p.days.last() == Some(&0))).take_while(|&&c| c > 0).count() as u32;
    let mut files: HashMap<&str, u32> = HashMap::new();
    for f in names.lines().filter(|l| !l.is_empty()) {
        *files.entry(f).or_default() += 1;
    }
    p.files = files.into_iter().map(|(n, c)| (n.to_string(), c)).collect();
    p.files.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    p.files.truncate(30);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_week() {
        let today = day_number(2026, 12, 27); // a Sunday
        let p = make("2026 12 27 09\u{1f}A\n2026 12 26 23\u{1f}B\n2026 12 26 10\u{1f}A\n2020 01 01 10\u{1f}A\n", "x\ny\nx\n", today);
        assert_eq!((p.total, p.streak, p.weekdays[6], p.weekdays[5]), (3, 2, 1, 2));
        assert_eq!(p.days.len(), 53 * 7);
        assert_eq!(p.people[0], ("A".to_string(), 2));
        assert_eq!(p.files[0], ("x".to_string(), 2));
    }
}
