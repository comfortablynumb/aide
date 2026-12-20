//! Line coverage reports: Go cover profiles and lcov tracefiles.

use serde::Serialize;
use std::collections::BTreeMap;

/// How often each line of each file ran, as a test run reported it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    /// File path as the report names it → 1-based line → hit count.
    pub files: BTreeMap<String, BTreeMap<usize, u64>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileCoverage {
    pub path: String,
    pub covered: usize,
    pub lines: usize,
}

/// Share of covered lines as a percentage with one decimal.
pub fn percent(covered: usize, lines: usize) -> f64 {
    if lines == 0 {
        return 0.0;
    }

    (covered as f64 * 1000.0 / lines as f64).round() / 10.0
}

impl Coverage {
    pub fn summary(&self) -> Vec<FileCoverage> {
        let row = |(path, lines): (&String, &BTreeMap<usize, u64>)| FileCoverage {
            path: path.clone(),
            covered: lines.values().filter(|hits| **hits > 0).count(),
            lines: lines.len(),
        };
        self.files.iter().map(row).collect()
    }

    /// Covered and measured lines over all files.
    pub fn totals(&self) -> (usize, usize) {
        self.summary().iter().fold((0, 0), |(covered, lines), file| (covered + file.covered, lines + file.lines))
    }

    fn hit(&mut self, path: &str, line: usize, hits: u64) {
        let entry = self.files.entry(path.to_string()).or_default().entry(line).or_default();
        *entry = (*entry).max(hits);
    }
}

/// Parses an lcov tracefile: `SF:` names a file, `DA:line,hits` a line.
pub fn parse_lcov(text: &str) -> Coverage {
    let mut coverage = Coverage::default();
    let mut file: Option<&str> = None;

    for line in text.lines().map(str::trim) {
        if let Some(path) = line.strip_prefix("SF:") {
            file = Some(path);
        } else if let Some((path, (number, hits))) = file.zip(line.strip_prefix("DA:").and_then(|data| data.split_once(','))) {
            let hits = hits.split(',').next().and_then(|hits| hits.parse::<u64>().ok());

            if let Some((number, hits)) = number.parse::<usize>().ok().zip(hits) {
                coverage.hit(path, number, hits);
            }
        }
    }

    coverage
}

/// One block of a Go cover profile: `file:12.34,15.2 statements count`.
fn go_block(line: &str) -> Option<(&str, usize, usize, u64)> {
    let (location, numbers) = line.split_once(' ')?;
    let (path, range) = location.rsplit_once(':')?;
    let (start, end) = range.split_once(',')?;
    let line_of = |position: &str| position.split('.').next()?.parse::<usize>().ok();
    let count = numbers.split(' ').nth(1)?.parse::<u64>().ok()?;
    Some((path, line_of(start)?, line_of(end)?, count))
}

/// Parses a Go cover profile. Files are named by import path; `module` (the
/// name in go.mod) is stripped so paths are relative to the module folder.
pub fn parse_go_profile(text: &str, module: &str) -> Coverage {
    let mut coverage = Coverage::default();

    for (path, start, end, count) in text.lines().skip_while(|line| line.starts_with("mode:")).filter_map(go_block) {
        let relative = path.strip_prefix(module).map_or(path, |rest| rest.trim_start_matches('/'));

        for line in start..=end {
            coverage.hit(relative, line, count);
        }
    }

    coverage
}

/// Whether `text` is a Go cover profile (else it is taken as lcov).
pub fn is_go_profile(text: &str) -> bool {
    text.trim_start().starts_with("mode:")
}

/// The module name declared in a go.mod file.
pub fn go_module_name(go_mod: &str) -> Option<&str> {
    go_mod.lines().find_map(|line| line.trim().strip_prefix("module ")).map(str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lcov_lines_per_file() {
        let coverage = parse_lcov("TN:\nSF:src/a.c\nDA:3,2\nDA:4,0\nDA:3,1\nend_of_record\nSF:/abs/b.c\nDA:1,5,hash\nend_of_record\n");
        assert_eq!(coverage.files["src/a.c"], BTreeMap::from([(3, 2), (4, 0)]));
        assert_eq!(coverage.summary()[1], FileCoverage { path: "src/a.c".into(), covered: 1, lines: 2 });
        assert_eq!(coverage.totals(), (2, 3));
        assert_eq!(percent(2, 3), 66.7);
    }

    #[test]
    fn reads_go_profiles_relative_to_the_module() {
        let profile = "mode: set\nexample.com/demo/main.go:5.20,7.2 1 1\nexample.com/demo/main.go:9.13,11.2 2 0\nexample.com/demo/sub/x.go:3.1,3.9 1 4\n";
        assert!(is_go_profile(profile) && !is_go_profile("SF:a\n"));
        let coverage = parse_go_profile(profile, "example.com/demo");
        assert_eq!(coverage.files["main.go"].iter().map(|(line, hits)| (*line, *hits)).collect::<Vec<_>>(), [(5, 1), (6, 1), (7, 1), (9, 0), (10, 0), (11, 0)]);
        assert_eq!(coverage.files["sub/x.go"][&3], 4);
        assert_eq!(go_module_name("// c\nmodule example.com/demo\n\ngo 1.21\n"), Some("example.com/demo"));
    }
}
