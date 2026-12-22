use std::sync::LazyLock;

use regex::Regex;
use unicode_width::UnicodeWidthChar;

static EMOJI_SEQUENCE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let emoji = r"(?:\p{Emoji_Modifier_Base}\p{Emoji_Modifier}|[\p{Emoji}--[#*0-9]]\x{FE0F}?)[\x{E0020}-\x{E007F}]*";
    Regex::new(&format!(
        r"[#*0-9]\x{{FE0F}}?\x{{20E3}}|\p{{Regional_Indicator}}{{2}}|{emoji}(?:\x{{200D}}{emoji})*"
    ))
    .ok()
});

static MARK: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^[\p{Mn}\p{Me}]$").ok());

pub fn string_width(text: &str) -> usize {
    if text.bytes().all(|byte| matches!(byte, 0x20..=0x7F)) {
        return text.len();
    }
    if !text.chars().any(joins_emoji) {
        return text.chars().map(char_width).sum();
    }
    let Some(sequences) = EMOJI_SEQUENCE.as_ref() else {
        return text.chars().map(char_width).sum();
    };
    let mut width = 0;
    let mut end = 0;
    for sequence in sequences.find_iter(text) {
        width += text[end..sequence.start()].chars().map(char_width).sum::<usize>();
        let mut chars = sequence.as_str().chars();
        width += match (chars.next(), chars.next()) {
            (Some(char), None) => char_width(char),
            _ => 2,
        };
        end = sequence.end();
    }
    width + text[end..].chars().map(char_width).sum::<usize>()
}

pub fn char_width(char: char) -> usize {
    match char.width() {
        None => 0,
        Some(0) if is_mark(char) => 0,
        Some(2) => 2,
        Some(_) if is_wide_emoji(char) => 2,
        Some(_) => 1,
    }
}

fn is_mark(char: char) -> bool {
    MARK.as_ref().is_none_or(|mark| mark.is_match(char.encode_utf8(&mut [0; 4])))
}

fn is_wide_emoji(char: char) -> bool {
    matches!(
        char,
        '\u{261D}'
            | '\u{26F9}'
            | '\u{270C}'
            | '\u{270D}'
            | '\u{1F3CB}'
            | '\u{1F3CC}'
            | '\u{1F574}'
            | '\u{1F575}'
            | '\u{1F590}'
    )
}

fn joins_emoji(char: char) -> bool {
    matches!(char, '\u{1F1E6}'..='\u{1F1FF}' | '\u{FE0F}' | '\u{20E3}' | '\u{200D}' | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}')
}
