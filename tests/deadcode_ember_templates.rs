#![cfg(feature = "js")]

#[path = "support/knip.rs"]
mod knip;

use knip::knip_parity;

#[test]
fn matches_knip_on_ember_template_files() {
    knip_parity("js-ember-templates");
}
