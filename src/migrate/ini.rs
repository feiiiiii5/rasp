use anyhow::{Result, anyhow};
use indexmap::IndexMap;

pub(crate) type Section = IndexMap<String, String>;

pub(crate) fn section(text: &str, names: &[&str]) -> Result<Option<(String, Section)>> {
    let mut ini = configparser::ini::Ini::new();
    ini.set_multiline(true);
    let map = ini.read(text.to_owned()).map_err(|error| anyhow!(error))?;
    Ok(names.iter().find_map(|name| {
        map.get(*name).map(|values| {
            let values = values
                .iter()
                .map(|(key, value)| {
                    (
                        key.replace('_', "-"),
                        value.clone().unwrap_or_default().trim().to_owned(),
                    )
                })
                .collect();
            ((*name).to_owned(), values)
        })
    }))
}

fn header(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .map(str::trim)
}

pub(crate) fn without_section(text: &str, name: &str) -> String {
    let mut kept = Vec::new();
    let mut inside = false;
    for line in text.split_inclusive('\n') {
        if let Some(found) = header(line) {
            inside = found.eq_ignore_ascii_case(name);
        }
        if !inside {
            kept.push(line);
        }
    }
    let mut result = kept.concat();
    while result.ends_with("\n\n") {
        result.truncate(result.len() - 1);
    }
    result
}

pub(crate) fn is_empty(text: &str) -> bool {
    text.lines().all(|line| {
        let line = line.trim();
        line.is_empty() || line.starts_with('#') || line.starts_with(';')
    })
}

pub(crate) fn list(value: &str) -> Vec<String> {
    value
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn flag(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{is_empty, list, section, without_section};

    #[test]
    fn reads_multiline_values_and_comments() {
        let text = "[metadata]\nname = shop\n\n[flake8]\nmax_line_length = 100\nextend-ignore =\n    # whitespace before ':'\n    E203,\n    W503\nper-file-ignores =\n    __init__.py:F401\n    tests/*:S101,D\n";
        let (name, values) = section(text, &["flake8"]).unwrap().unwrap();
        assert_eq!(name, "flake8");
        assert_eq!(values["max-line-length"], "100");
        assert_eq!(list(&values["extend-ignore"]), ["E203", "W503"]);
        assert_eq!(
            values["per-file-ignores"]
                .lines()
                .map(str::trim)
                .collect::<Vec<_>>(),
            ["__init__.py:F401", "tests/*:S101,D"]
        );
    }

    #[test]
    fn removes_one_section_and_keeps_the_rest() {
        let text = "[metadata]\nname = shop\n\n[flake8]\nmax-line-length = 100\n\n[isort]\nprofile = black\n";
        assert_eq!(
            without_section(text, "flake8"),
            "[metadata]\nname = shop\n\n[isort]\nprofile = black\n"
        );
        assert!(is_empty(&without_section(
            "# config\n[flake8]\nselect = E\n",
            "flake8"
        )));
    }
}
