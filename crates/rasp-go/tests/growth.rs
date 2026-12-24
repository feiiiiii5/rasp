use std::fmt::Write;
use std::time::{Duration, Instant};

use rasp_go::{FormatError, Options, format};

const LIMIT: Duration = Duration::from_secs(20);

fn settles_in_time(source: &str) -> Result<String, FormatError> {
    let start = Instant::now();
    let output = format(source, Options { simplify: true })?;
    let elapsed = start.elapsed();
    assert!(elapsed < LIMIT, "{} bytes took {elapsed:?}", source.len());
    Ok(output)
}

#[test]
fn a_long_method_chain_grows_in_a_straight_line() -> Result<(), FormatError> {
    let mut source = String::from("package a\n\nvar x = a");
    for index in 0..30_000 {
        let _ = write!(source, ".b{index}(1)");
    }
    source.push('\n');
    assert_eq!(settles_in_time(&source)?, source);
    Ok(())
}

#[test]
fn many_runs_of_imports_with_comments_are_sorted_in_a_straight_line() -> Result<(), FormatError> {
    const RUNS: usize = 60_000;
    let mut source = String::from("package a\n\nimport (\n");
    let mut sorted = source.clone();
    for index in 0..RUNS {
        let end = if index + 1 == RUNS { "" } else { "\n" };
        let _ = write!(source, "\t\"m{index}b\" // c\n\t\"m{index}a\"\n{end}");
        let _ = write!(sorted, "\t\"m{index}a\"\n\t\"m{index}b\" // c\n{end}");
    }
    source.push_str(")\n");
    sorted.push_str(")\n");
    assert_eq!(settles_in_time(&source)?, sorted);
    Ok(())
}

#[test]
fn many_empty_groups_with_comments_are_dropped_in_a_straight_line() -> Result<(), FormatError> {
    let source = format!("package a\n\n{}", "var ()\n\n// c\n\n".repeat(60_000));
    let output = settles_in_time(&source)?;
    assert_eq!(output.matches("// c").count(), 60_000);
    assert!(!output.contains("var"));
    Ok(())
}
