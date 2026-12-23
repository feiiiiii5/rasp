#![cfg(feature = "js")]

#[path = "support/knip.rs"]
mod knip;

use knip::knip_parity;

#[test]
fn matches_knip_on_the_node_test_runner() {
    knip_parity("js-node-test");
}
