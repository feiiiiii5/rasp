# Third-party code

rasp contains code that was copied or ported from other projects. Each folder keeps the notice of its origin. The crates that Cargo downloads are not listed here; `Cargo.lock` names them.

| Code                                      | Origin                                                                                     | License      | Notice                                                                          |
| ----------------------------------------- | ------------------------------------------------------------------------------------------ | ------------ | ------------------------------------------------------------------------------- |
| `crates/rasp-svelte-fmt`                  | Port of [prettier-plugin-svelte](https://github.com/sveltejs/prettier-plugin-svelte) 4.2.0 | MIT          | [LICENSE](crates/rasp-svelte-fmt/LICENSE)                                       |
| `crates/rasp-oxc-*`, `crates/rasp-oxlint` | [oxc](https://github.com/oxc-project/oxc)                                                  | MIT          | `LICENSE` in each folder, such as [this one](crates/rasp-oxc-formatter/LICENSE) |
| `crates/rasp-ruff`                        | [ruff](https://github.com/astral-sh/ruff)                                                  | MIT          | [LICENSE](crates/rasp-ruff/LICENSE)                                             |
| `crates/rasp-go`                          | [Go](https://github.com/golang/go)                                                         | BSD-3-Clause | [LICENSE-BSD-3-Clause](crates/rasp-go/LICENSE-BSD-3-Clause)                     |
| `crates/rasp-grep`                        | [ripgrep](https://github.com/BurntSushi/ripgrep)                                           | MIT          | [LICENSE-MIT](crates/rasp-grep/LICENSE-MIT)                                     |
| `src/files`                               | [fd](https://github.com/sharkdp/fd)                                                        | MIT          | [LICENSE-fd](src/files/LICENSE-fd)                                              |
| `data/knip-*.json`                        | [knip](https://github.com/webpro-nl/knip)                                                  | ISC          | [LICENSE-knip](data/LICENSE-knip)                                               |
| `data/languages.json`                     | [tokei](https://github.com/XAMPPRocky/tokei)                                               | MIT          | [LICENSE-tokei](data/LICENSE-tokei)                                             |
| `data/vulture-whitelists`                 | [vulture](https://github.com/jendrikseipp/vulture)                                         | MIT          | [LICENSE-vulture](data/LICENSE-vulture)                                         |
