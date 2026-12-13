//! Python test runners report different totals and use different streams.
//! Read only the terminal summary from the runner's own stream.
use std::collections::BTreeSet;

fn seconds(text: &str) -> Option<()> {
    let value = text.strip_suffix('s')?;
    let (integer, fraction) = value.split_once('.')?;
    (!integer.is_empty()
        && !fraction.is_empty()
        && integer
            .bytes()
            .chain(fraction.bytes())
            .all(|c| c.is_ascii_digit()))
    .then_some(())
}

pub(super) fn pytest(output: &str) -> Option<(usize, usize)> {
    let stdout = output
        .split_once("\nstderr\n")
        .map_or(output, |(out, _)| out);
    let summary = stdout
        .trim_end()
        .lines()
        .next_back()?
        .trim_matches('=')
        .trim();
    let (counts, time) = summary.rsplit_once(" in ")?;
    // Longer runs can also print a parenthesized clock duration.
    let time = if let Some((seconds, clock)) = time.split_once(" (") {
        let clock = clock.strip_suffix(')')?;
        if clock.is_empty() || !clock.bytes().all(|c| c.is_ascii_digit() || c == b':') {
            return None;
        }
        seconds
    } else {
        time
    };
    seconds(time)?;
    let mut passed = 0;
    let mut failed = 0;
    let mut seen = BTreeSet::new();
    for part in counts.split(", ") {
        let (count, label) = part.split_once(' ')?;
        let count = count.parse::<usize>().ok()?;
        let label = match label {
            "error" | "errors" => "errors",
            "warning" | "warnings" => "warnings",
            other => other,
        };
        if !seen.insert(label) {
            return None;
        }
        match label {
            "passed" => passed = count,
            "failed" => failed = count,
            // A collection or setup error alone cannot reproduce a failing assertion.
            "errors" if count > 0 => return None,
            "errors" => {}
            "skipped" | "deselected" | "xfailed" | "xpassed" | "warnings" | "rerun" => {}
            _ => return None,
        }
    }
    Some((passed, failed))
}

pub(super) fn unittest(output: &str) -> Option<(usize, usize)> {
    let stderr = output
        .split_once("\nstderr\n")
        .map_or(output, |(_, err)| err);
    let mut lines = stderr
        .lines()
        .rev()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let status = lines.next()?;
    let (total, time) = lines.next()?.strip_prefix("Ran ")?.split_once(" in ")?;
    seconds(time)?;
    let (count, unit) = total.split_once(' ')?;
    let count = count.parse::<usize>().ok()?;
    if unit != if count == 1 { "test" } else { "tests" } {
        return None;
    }
    if status == "OK" {
        return Some((count, 0));
    }
    let (state, details) = status.strip_suffix(')')?.split_once(" (")?;
    let mut passed = count;
    let mut failed = 0usize;
    let mut seen = BTreeSet::new();
    for field in details.split(", ") {
        let (label, value) = field.split_once('=')?;
        let value = value.parse::<usize>().ok()?;
        if !seen.insert(label) {
            return None;
        }
        match label {
            "failures" => failed = value,
            "errors" | "unexpected successes" if value > 0 => return None,
            "errors" | "unexpected successes" => {}
            "skipped" | "expected failures" => {}
            _ => return None,
        }
        passed = passed.checked_sub(value)?;
    }
    match (state, failed) {
        ("OK", 0) | ("FAILED", 1..) => Some((passed, failed)),
        _ => None,
    }
}
