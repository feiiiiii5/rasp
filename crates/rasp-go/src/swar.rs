pub(crate) const WORD: usize = 8;

const ONES: u64 = 0x0101_0101_0101_0101;
const HIGH: u64 = 0x80 * ONES;
const LOW: u64 = !HIGH;
const CASE: u64 = 0x20 * ONES;

pub(crate) fn load(bytes: &[u8], at: usize) -> u64 {
    if let Some(word) = bytes.get(at..at + WORD) {
        return u64::from_le_bytes(word.try_into().unwrap_or_default());
    }
    let mut word = [0; WORD];
    let rest = bytes.get(at..).unwrap_or_default();
    for (to, from) in word.iter_mut().zip(rest) {
        *to = *from;
    }
    u64::from_le_bytes(word)
}

const fn at_least(low_bits: u64, first: u8) -> u64 {
    low_bits + (0x80 - first as u64) * ONES
}

const fn within(low_bits: u64, first: u8, last: u8) -> u64 {
    at_least(low_bits, first) & !at_least(low_bits, last + 1)
}

const fn equal(low_bits: u64, byte: u8) -> u64 {
    !at_least(low_bits ^ (byte as u64 * ONES), 1)
}

const fn leading(matches: u64) -> usize {
    (!matches & HIGH).trailing_zeros() as usize / WORD
}

pub(crate) const fn identifier_length(word: u64) -> usize {
    let low = word & LOW;
    let named = within(low | CASE, b'a', b'z') | within(low, b'0', b'9') | equal(low, b'_');
    leading(named & !word)
}

pub(crate) const fn blank_length(word: u64) -> usize {
    let low = word & LOW;
    let blank = equal(low, b' ') | equal(low, b'\t') | equal(low, b'\r');
    leading(blank & !word)
}

pub(crate) const fn first_bytes(word: u64, count: usize) -> u64 {
    if count >= WORD {
        word
    } else {
        word & ((1 << (WORD * count)) - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slow_length(bytes: [u8; WORD], matches: impl Fn(u8) -> bool) -> usize {
        bytes.iter().take_while(|byte| matches(**byte)).count()
    }

    #[test]
    fn lengths_agree_with_a_loop_over_the_bytes() {
        for byte in 0..=u8::MAX {
            for at in 0..WORD {
                for around in [b'a', b'Z', b'0', b'_', b' ', b'\t', 0, 0x80, 0xFF] {
                    let mut bytes = [around; WORD];
                    bytes[at] = byte;
                    let word = u64::from_le_bytes(bytes);
                    let named = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
                    let blank = |byte| matches!(byte, b' ' | b'\t' | b'\r');
                    assert_eq!(identifier_length(word), slow_length(bytes, named));
                    assert_eq!(blank_length(word), slow_length(bytes, blank));
                }
            }
        }
    }

    #[test]
    fn a_word_near_the_end_is_filled_with_zeros() {
        assert_eq!(load(b"abc", 1), u64::from_le_bytes(*b"bc\0\0\0\0\0\0"));
        assert_eq!(load(b"abc", 3), 0);
        assert_eq!(load(b"abc", 9), 0);
        assert_eq!(first_bytes(load(b"abcdefgh", 0), 3), load(b"abc", 0));
        assert_eq!(first_bytes(load(b"abcdefgh", 0), 8), load(b"abcdefgh", 0));
    }
}
