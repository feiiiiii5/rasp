#![cfg(feature = "js")]

#[path = "support/knip.rs"]
mod knip;

use knip::knip_parity;

#[test]
fn matches_knip_on_a_config_built_by_a_function() {
    knip_parity("js-config-functions");
}

#[test]
fn matches_knip_on_its_own_config_script() {
    knip_parity("js-config-script");
}
