//! The report of everything a translator has to fix, grouped by file.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use translation::{File, Problem};

/// The most problems of a file that the short report lists.
const SHOWN_MAX: usize = 20;

/// The first problems of each file, with how many there are. The full list is [`full`].
#[must_use]
pub fn short(problems: &[Problem]) -> String {
    write(problems, SHOWN_MAX)
}

/// Every problem.
#[must_use]
pub fn full(problems: &[Problem]) -> String {
    write(problems, usize::MAX)
}

fn write(problems: &[Problem], shown_max: usize) -> String {
    let mut told = HashSet::new();
    let mut files: BTreeMap<File, Vec<&Problem>> = BTreeMap::new();
    // A text that shows in several places has the same problem in each.
    for problem in problems.iter().filter(|problem| told.insert(*problem)) {
        files.entry(problem.place.file).or_default().push(problem);
    }
    let mut report = format!("The translation has {}.\n", count(told.len()));
    for (file, problems) in files {
        let _ = writeln!(report, "\n{file}: {}", count(problems.len()));
        for problem in problems.iter().take(shown_max) {
            let _ = writeln!(report, "  {problem}");
        }
        if problems.len() > shown_max {
            let _ = writeln!(report, "  ... and {} more.", problems.len() - shown_max);
        }
    }
    report
}

fn count(problems: usize) -> String {
    let plural = if problems == 1 { "" } else { "s" };
    format!("{problems} problem{plural}")
}

#[cfg(test)]
mod tests {
    use translation::Place;

    use super::*;

    #[test]
    fn problems_are_grouped_by_file_told_once_and_cut_short() {
        let mut problems: Vec<Problem> = (0..30)
            .map(|scene| Problem::new(Place::seen(format!("scene {scene}")), "is missing."))
            .collect();
        let label = Problem::new(Place::json("images.config_text.font"), "is too wide.");
        problems.extend([label.clone(), label]);
        let short = short(&problems);
        assert!(
            short.starts_with(
                "The translation has 31 problems.\n\ntranslation.json: 1 problem\n  \
                 images.config_text.font: is too wide.\n\nSeen.txt: 30 problems\n  scene 0: is \
                 missing.\n"
            ),
            "{short}"
        );
        assert!(
            short.ends_with("  scene 19: is missing.\n  ... and 10 more.\n"),
            "{short}"
        );
        assert!(full(&problems).ends_with("  scene 29: is missing.\n"));
    }
}
