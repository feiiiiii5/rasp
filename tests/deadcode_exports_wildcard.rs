#![cfg(feature = "js")]

#[path = "support/knip.rs"]
mod knip;

use knip::knip_parity;

#[test]
fn matches_knip_on_wildcard_exports() {
    knip_parity("js-exports-wildcard");
}
