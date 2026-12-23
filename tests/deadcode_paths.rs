#![cfg(feature = "js")]

#[path = "support/knip.rs"]
mod knip;

use knip::knip_parity;

#[test]
fn matches_knip_on_aliases_in_configs() {
    knip_parity("js-config-aliases");
}

#[test]
fn matches_knip_on_paths_of_a_workspace() {
    knip_parity("js-workspace-paths");
}
