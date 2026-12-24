#![cfg(feature = "js")]

#[path = "support/knip.rs"]
mod knip;

use knip::knip_parity;

#[test]
fn matches_knip_on_html_pages_and_import_globs() {
    knip_parity("js-vite-html");
}

#[test]
fn matches_knip_on_worker_urls() {
    knip_parity("js-worker-urls");
}
