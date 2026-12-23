#![cfg(feature = "js")]

#[path = "support/knip.rs"]
mod knip;

use knip::knip_parity;

#[test]
fn matches_knip_on_missing_imports() {
    knip_parity("js-unresolved-rules");
}
