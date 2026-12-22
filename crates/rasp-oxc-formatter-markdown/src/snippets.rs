pub fn has_snippet_line(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim().trim_start_matches(';');
        let Some(rest) = line
            .strip_prefix('-')
            .and_then(|rest| rest.trim_start_matches('-').strip_prefix("8<-"))
        else {
            return false;
        };
        let rest = rest.trim_start_matches('-');
        let path = rest.trim_start_matches([' ', '\t']);
        rest.is_empty() || (path.len() < rest.len() && path.starts_with(['"', '\'']))
    })
}
