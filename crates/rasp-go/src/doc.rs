mod blocks;
pub(crate) mod chars;
mod doc_link;
mod inline;
mod lines;
mod link_definitions;
mod spans;
mod url;

pub(crate) fn reformat(text: &str) -> String {
    let source: Vec<&str> = text.split('\n').collect();
    let (blocks, mut links) = blocks::parse(&lines::unindent(&source));
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 && block.needs_blank_before() {
            out.push('\n');
        }
        block.print(&mut out, &mut links);
    }
    links.print(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::reformat;

    #[test]
    fn empty_text_stays_empty() {
        assert_eq!(reformat(""), "");
        assert_eq!(reformat(" \n\t\n"), "");
    }

    #[test]
    fn headings_are_normalized() {
        assert_eq!(
            reformat("Intro.\n\nOld Heading\n\nText."),
            "Intro.\n\n# Old Heading\n\nText.\n"
        );
        assert_eq!(reformat("#\tNew heading\nText."), "#\tNew heading\nText.\n");
        assert_eq!(reformat("#\tNew heading"), "# New heading\n");
    }

    #[test]
    fn old_headings_allow_only_possessive_quotes_and_inner_dots() {
        let is_heading = |line: &str| {
            reformat(&format!("Intro.\n\n{line}\n\nText.")).contains(&format!("# {line}\n"))
        };
        assert!(is_heading("Go's Version 1..2"));
        assert!(!is_heading("Go's's"));
        assert!(!is_heading("Don't"));
        assert!(!is_heading("One. Two"));
    }

    #[test]
    fn lists_get_canonical_markers() {
        assert_eq!(
            reformat("List:\n* a\n  b\n* c"),
            "List:\n  - a\n    b\n  - c\n"
        );
        assert_eq!(
            reformat("List:\n\n 1) a\n\n 2) b"),
            "List:\n\n 1. a\n\n 2. b\n"
        );
    }

    #[test]
    fn code_blocks_are_indented_with_one_tab() {
        assert_eq!(
            reformat("Run:\n    if x {\n      y\n    }\ndone"),
            "Run:\n\n\tif x {\n\t  y\n\t}\n\ndone\n"
        );
    }

    #[test]
    fn quotes_are_replaced_outside_urls() {
        assert_eq!(reformat("``a'' ```b''"), "\u{201c}a\u{201d} ```b\u{201d}\n");
        assert_eq!(reformat("http://x/a''b"), "http://x/a''b\n");
    }

    #[test]
    fn link_definitions_move_to_the_end_with_unused_ones_last() {
        assert_eq!(
            reformat("[a]: http://a\n[b]: http://b\n\nSee [b]."),
            "See [b].\n\n[b]: http://b\n\n[a]: http://a\n"
        );
    }

    #[test]
    fn doc_links_switch_off_url_detection() {
        assert_eq!(reformat("[math.Sin] ''"), "[math.Sin] \u{201d}\n");
    }

    #[test]
    fn many_unclosed_brackets_in_urls_stay_fast() {
        let text = "http://a(".repeat(200_000);
        assert_eq!(reformat(&text), format!("{text}\n"));
    }
}
