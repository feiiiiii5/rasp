pub(crate) const SLOT_BITS: u32 = 17;
pub(crate) const OFFSET_BITS: u32 = 22;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Place {
    pub(crate) slot: u32,
    pub(crate) tag: u32,
}

pub(crate) fn place(word: &str) -> Place {
    let hash = word.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte.to_ascii_lowercase())).wrapping_mul(0x0100_0193)
    });
    let mixed = (hash ^ (hash >> 15)).wrapping_mul(0x9e37_79b1);
    Place {
        slot: mixed >> (u32::BITS - SLOT_BITS),
        tag: mixed & ((1 << (u32::BITS - OFFSET_BITS)) - 1),
    }
}
