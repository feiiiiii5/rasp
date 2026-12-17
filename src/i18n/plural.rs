pub(crate) const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

const OTHER: &[&str] = &["other"];
const ONE: &[&str] = &["one", "other"];
const ONE_MANY: &[&str] = &["one", "many", "other"];
const ZERO_ONE: &[&str] = &["zero", "one", "other"];
const ONE_TWO: &[&str] = &["one", "two", "other"];
const ONE_FEW: &[&str] = &["one", "few", "other"];
const ONE_FEW_MANY: &[&str] = &["one", "few", "many", "other"];
const ONE_TWO_FEW: &[&str] = &["one", "two", "few", "other"];
const ONE_TWO_FEW_MANY: &[&str] = &["one", "two", "few", "many", "other"];
const ALL: &[&str] = &["zero", "one", "two", "few", "many", "other"];

const TABLE: &[(&[&str], &[&str])] = &[
    (
        &[
            "bm", "bo", "dz", "hnj", "id", "ig", "ii", "in", "ja", "jbo", "jv", "jw", "kde", "kea",
            "km", "ko", "lkt", "lo", "ms", "my", "nqo", "osa", "sah", "ses", "sg", "su", "th",
            "to", "tpi", "vi", "wo", "yo", "yue", "zh",
        ],
        OTHER,
    ),
    (
        &["ca", "es", "fr", "it", "lld", "pt", "scn", "vec"],
        ONE_MANY,
    ),
    (&["ksh", "lag", "lv", "prg"], ZERO_ONE),
    (
        &[
            "he", "iu", "iw", "naq", "sat", "se", "sma", "smi", "smj", "smn", "sms",
        ],
        ONE_TWO,
    ),
    (&["bs", "hr", "mo", "ro", "sh", "shi", "sr"], ONE_FEW),
    (&["be", "cs", "lt", "pl", "ru", "sk", "uk"], ONE_FEW_MANY),
    (&["dsb", "gd", "hsb", "sl"], ONE_TWO_FEW),
    (&["br", "ga", "gv", "mt"], ONE_TWO_FEW_MANY),
    (&["ar", "ars", "cy", "kw"], ALL),
];

const LANGUAGES: &[&str] = &[
    "aa", "ab", "ae", "af", "ak", "am", "an", "ar", "as", "av", "ay", "az", "ba", "be", "bg", "bh",
    "bi", "bm", "bn", "bo", "br", "bs", "ca", "ce", "ch", "co", "cr", "cs", "cu", "cv", "cy", "da",
    "de", "dv", "dz", "ee", "el", "en", "eo", "es", "et", "eu", "fa", "ff", "fi", "fj", "fo", "fr",
    "fy", "ga", "gd", "gl", "gn", "gu", "gv", "ha", "he", "hi", "ho", "hr", "ht", "hu", "hy", "hz",
    "ia", "id", "ie", "ig", "ii", "ik", "io", "is", "it", "iu", "ja", "jv", "ka", "kg", "ki", "kj",
    "kk", "kl", "km", "kn", "ko", "kr", "ks", "ku", "kv", "kw", "ky", "la", "lb", "lg", "li", "ln",
    "lo", "lt", "lu", "lv", "mg", "mh", "mi", "mk", "ml", "mn", "mr", "ms", "mt", "my", "na", "nb",
    "nd", "ne", "ng", "nl", "nn", "no", "nr", "nv", "ny", "oc", "oj", "om", "or", "os", "pa", "pi",
    "pl", "ps", "pt", "qu", "rm", "rn", "ro", "ru", "rw", "sa", "sc", "sd", "se", "sg", "si", "sk",
    "sl", "sm", "sn", "so", "sq", "sr", "ss", "st", "su", "sv", "sw", "ta", "te", "tg", "th", "ti",
    "tk", "tl", "tn", "to", "tr", "ts", "tt", "tw", "ty", "ug", "uk", "ur", "uz", "ve", "vi", "vo",
    "wa", "wo", "xh", "yi", "yo", "za", "zh", "zu", "fil", "haw", "yue", "ast", "ckb", "kab",
    "ceb",
];

pub(crate) fn is_locale(code: &str) -> bool {
    let mut parts = code.split(['-', '_']);
    let Some(lang) = parts.next() else {
        return false;
    };
    if !LANGUAGES.contains(&lang) {
        return false;
    }
    parts.all(|part| {
        let len = part.len();
        (len == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()))
            || (len == 3 && part.bytes().all(|b| b.is_ascii_digit()))
            || (len == 4 && part.bytes().all(|b| b.is_ascii_alphabetic()))
    })
}

pub(crate) fn same_language(a: &str, b: &str) -> bool {
    language(a) == language(b)
}

pub(crate) fn language(locale: &str) -> String {
    locale
        .split(['-', '_', '@', '.'])
        .next()
        .unwrap_or(locale)
        .to_ascii_lowercase()
}

pub(crate) fn categories(locale: &str) -> &'static [&'static str] {
    let lang = language(locale);
    if locale.eq_ignore_ascii_case("pt-PT") || locale.eq_ignore_ascii_case("pt_PT") {
        return ONE_MANY;
    }
    TABLE
        .iter()
        .find(|(langs, _)| langs.contains(&lang.as_str()))
        .map_or(ONE, |(_, cats)| cats)
}

pub(crate) fn covered(category: &str, selectors: &std::collections::BTreeSet<String>) -> bool {
    selectors.contains(category)
        || match category {
            "zero" => selectors.contains("=0"),
            "one" => selectors.contains("=1"),
            "two" => selectors.contains("=2"),
            _ => false,
        }
}

pub(crate) fn is_category(word: &str) -> bool {
    CATEGORIES.contains(&word)
}

#[cfg(test)]
mod tests {
    use super::categories;

    #[test]
    fn cldr_categories_per_locale() {
        assert_eq!(categories("en"), ["one", "other"], "en");
        assert_eq!(categories("ru-RU"), ["one", "few", "many", "other"], "ru");
        assert_eq!(categories("ja"), ["other"], "ja");
        assert_eq!(
            categories("ar"),
            ["zero", "one", "two", "few", "many", "other"],
            "ar"
        );
        assert_eq!(categories("fr_CA"), ["one", "many", "other"], "fr");
        assert_eq!(categories("pl"), ["one", "few", "many", "other"], "pl");
        assert_eq!(categories("zz"), ["one", "other"], "unknown");
        assert!(
            super::is_locale("pt-BR") && super::is_locale("zh_Hans") && super::is_locale("es-419"),
            "valid"
        );
        assert!(
            !super::is_locale("ui") && !super::is_locale("en-toolong"),
            "invalid"
        );
    }
}
