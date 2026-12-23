use unicode_general_category::{GeneralCategory, get_general_category};

const RECENT_LETTERS: [(char, char); 25] = [
    ('\u{88f}', '\u{88f}'),
    ('\u{c5c}', '\u{c5c}'),
    ('\u{cdc}', '\u{cdc}'),
    ('\u{a7ce}', '\u{a7cf}'),
    ('\u{a7d2}', '\u{a7d2}'),
    ('\u{a7d4}', '\u{a7d4}'),
    ('\u{a7f1}', '\u{a7f1}'),
    ('\u{10940}', '\u{10959}'),
    ('\u{10ec5}', '\u{10ec7}'),
    ('\u{11db0}', '\u{11ddb}'),
    ('\u{16ea0}', '\u{16eb8}'),
    ('\u{16ebb}', '\u{16ed3}'),
    ('\u{16ff2}', '\u{16ff3}'),
    ('\u{187f8}', '\u{187ff}'),
    ('\u{18d09}', '\u{18d1e}'),
    ('\u{18d80}', '\u{18df2}'),
    ('\u{1e6c0}', '\u{1e6de}'),
    ('\u{1e6e0}', '\u{1e6e2}'),
    ('\u{1e6e4}', '\u{1e6e5}'),
    ('\u{1e6e7}', '\u{1e6ed}'),
    ('\u{1e6f0}', '\u{1e6f4}'),
    ('\u{1e6fe}', '\u{1e6ff}'),
    ('\u{2b73a}', '\u{2b73f}'),
    ('\u{2cea2}', '\u{2cead}'),
    ('\u{323b0}', '\u{33479}'),
];

pub(crate) fn is_letter(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic();
    }
    matches!(
        get_general_category(c),
        GeneralCategory::UppercaseLetter
            | GeneralCategory::LowercaseLetter
            | GeneralCategory::TitlecaseLetter
            | GeneralCategory::ModifierLetter
            | GeneralCategory::OtherLetter
    ) || RECENT_LETTERS
        .iter()
        .any(|&(first, last)| (first..=last).contains(&c))
}

pub(crate) fn is_digit(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_digit();
    }
    get_general_category(c) == GeneralCategory::DecimalNumber
        || ('\u{11de0}'..='\u{11de9}').contains(&c)
}

pub(crate) fn is_upper(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_uppercase();
    }
    get_general_category(c) == GeneralCategory::UppercaseLetter
        || matches!(
            c,
            '\u{a7ce}' | '\u{a7d2}' | '\u{a7d4}' | '\u{16ea0}'..='\u{16eb8}'
        )
}

pub(crate) fn is_punctuation(c: char) -> bool {
    matches!(
        get_general_category(c),
        GeneralCategory::ConnectorPunctuation
            | GeneralCategory::DashPunctuation
            | GeneralCategory::OpenPunctuation
            | GeneralCategory::ClosePunctuation
            | GeneralCategory::InitialPunctuation
            | GeneralCategory::FinalPunctuation
            | GeneralCategory::OtherPunctuation
    ) || c == '\u{10ed0}'
}

#[cfg(test)]
mod tests {
    use super::{is_digit, is_letter, is_punctuation, is_upper};

    #[test]
    fn category_sizes_match_unicode_17() {
        let count =
            |predicate: fn(char) -> bool| ('\0'..='\u{3ffff}').filter(|&c| predicate(c)).count();
        assert_eq!(count(is_letter), 145_672);
        assert_eq!(count(is_upper), 1886);
        assert_eq!(count(is_digit), 770);
        assert_eq!(count(is_punctuation), 856);
    }
}
