# rasp real-world evaluation

rasp against the tools it replaces on 100 popular public repositories pinned in `eval/repos.toml`.

Measured on Intel Xeon Processor (Cascadelake) (8 cores, 31 GB RAM) with rasp 0.1.1 built in release mode and hyperfine 2.0.0. Benchmarks ran one at a time; every tool used its default parallelism.

Every command runs from the repository root with the repository's own configuration where the tool finds one. ESLint uses a fixed config (`@eslint/js` recommended plus `typescript-eslint` recommended) because most repos' configs need plugins that are not installed. JS tools run only on repos that contain JS or TS, Python tools only on repos that contain Python. `rasp fmt --check` and `rasp lint` always cover every language they support, so on mixed repos they do more work than any single tool they are compared with. This matters most against ruff: ruff format and ruff check only touch Python, while rasp also formats the repo's Markdown, YAML, JSON and other files in the same run. A tool that crashed or timed out on a repo is left out of that comparison and counted in the failure columns. When prettier or ESLint finished the run but exited 2 (a file it could not parse, or stale ESLint suppressions), its single timed run is kept. Commands that take 10 s or more are timed once; faster ones get a warmup and 3 to 10 hyperfine runs. Only speed and memory are compared here, not whether the outputs agree; formatter parity is measured separately on the fmt docs page.

Regenerate with `python3 eval/run.py toolchain && python3 eval/run.py bench && python3 eval/run.py report`.

## Headline

- `rasp fmt` vs biome: rasp 2.65x faster at the median over 66 repos (geomean 2.58x); rasp slower on 5 of them.
- `rasp fmt` vs black: rasp 39.35x faster at the median over 28 repos (geomean 43.54x); rasp slower on 1 of them.
- `rasp fmt` vs prettier: rasp 123.40x faster at the median over 63 repos (geomean 68.23x); rasp slower on 4 of them.
- `rasp fmt` vs ruff format: rasp 3.98x slower at the median over 27 repos (geomean 0.24x); rasp slower on 26 of them.
- `rasp lint` vs eslint: rasp 121.86x faster at the median over 50 repos (geomean 125.55x); rasp slower on 0 of them.
- `rasp lint` vs flake8: rasp 26.90x faster at the median over 14 repos (geomean 21.47x); rasp slower on 1 of them.
- `rasp lint` vs oxlint: rasp 1.52x faster at the median over 50 repos (geomean 1.57x); rasp slower on 10 of them.
- `rasp lint` vs ruff check: rasp 3.68x slower at the median over 14 repos (geomean 0.33x); rasp slower on 12 of them.
- `rasp spell` vs typos: rasp 1.10x faster at the median over 100 repos (geomean 1.21x); rasp slower on 25 of them.
- `rasp grep` vs rg: rasp 2.86x slower at the median over 100 repos (geomean 0.33x); rasp slower on 98 of them.
- `rasp files` vs fd: rasp 3.45x slower at the median over 100 repos (geomean 0.29x); rasp slower on 100 of them.
- `rasp loc` vs tokei: rasp 1.15x faster at the median over 100 repos (geomean 1.04x); rasp slower on 34 of them.
- `rasp check` (native policy rules, nothing comparable to time it against): median 106 ms, slowest 1.31 s.
- Toolchain: 11 replaced tools take 248.5 MB with 103 transitive dependencies; rasp is one 73.4 MB binary with none.
- Config files: 704 tool config files across 71 repos (median 2.0, max 191).

## Speed by command

Startup alone (`--version`, median): rasp 43 ms, rg 2 ms, fd 2 ms, tokei 2 ms, typos 10 ms. Process start is not the gap, but `rasp grep` and `rasp files` still carry a fixed cost of tens of milliseconds per run even on tiny repos (in an empty directory `rasp files` ranged from 14 ms to 91 ms across runs), which dominates against rg and fd, which finish in a few milliseconds.

Speedup is the replaced tool's median wall time divided by rasp's on the same repo; below 1x means rasp was slower. RSS ratio is the tool's peak RSS divided by rasp's.

| Command | Compared with | Repos | Median speedup | Geomean | Range | Total rasp | Total tool | Median RSS ratio | rasp slower on | Tool failed | rasp failed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `rasp fmt` | biome | 66 | 2.65x | 2.58x | 0.05x to 290.84x | 49.23 s | 312.52 s | 1.33x | 5 | 0 | 1 |
| `rasp fmt` | black | 28 | 39.35x | 43.54x | 0.83x to 585.19x | 21.05 s | 931.95 s | 0.70x | 1 | 2 | 0 |
| `rasp fmt` | prettier | 63 | 123.40x | 68.23x | 0.66x to 377.66x | 43.05 s | 4914.49 s | 5.32x | 4 | 3 | 1 |
| `rasp fmt` | ruff format | 27 | 0.25x | 0.24x | 0.04x to 1.08x | 20.11 s | 6.35 s | 0.37x | 26 | 3 | 0 |
| `rasp lint` | eslint | 50 | 121.86x | 125.55x | 12.36x to 709.34x | 20.56 s | 2786.54 s | 11.91x | 0 | 1 | 16 |
| `rasp lint` | flake8 | 14 | 26.90x | 21.47x | 0.62x to 112.97x | 7.90 s | 106.84 s | 0.78x | 1 | 0 | 16 |
| `rasp lint` | oxlint | 50 | 1.52x | 1.57x | 0.39x to 7.22x | 20.56 s | 28.00 s | 3.05x | 10 | 0 | 17 |
| `rasp lint` | ruff check | 14 | 0.27x | 0.33x | 0.12x to 1.14x | 7.90 s | 7.61 s | 0.52x | 12 | 0 | 16 |
| `rasp spell` | typos | 100 | 1.10x | 1.21x | 0.27x to 44.11x | 115.76 s | 270.81 s | 0.77x | 25 | 0 | 0 |
| `rasp grep` | rg | 100 | 0.35x | 0.33x | 0.09x to 1.08x | 8.54 s | 4.73 s | 0.26x | 98 | 0 | 0 |
| `rasp files` | fd | 100 | 0.29x | 0.29x | 0.09x to 0.97x | 6.00 s | 2.41 s | 0.31x | 100 | 0 | 0 |
| `rasp loc` | tokei | 100 | 1.15x | 1.04x | 0.10x to 3.70x | 13.21 s | 20.20 s | 0.26x | 34 | 0 | 0 |

## Where rasp is slower

| Command | Compared with | Repo | Speedup |
| --- | --- | --- | --- |
| `rasp fmt` | ruff format | mattermost/mattermost-mobile | 0.04x |
| `rasp fmt` | biome | calcom/cal.com | 0.05x |
| `rasp fmt` | ruff format | vercel/next.js | 0.07x |
| `rasp fmt` | ruff format | mermaid-js/mermaid | 0.08x |
| `rasp files` | fd | coil-kt/coil | 0.09x |
| `rasp grep` | rg | BurntSushi/ripgrep | 0.09x |
| `rasp fmt` | ruff format | jesseduffield/lazygit | 0.09x |
| `rasp fmt` | ruff format | streamlit/streamlit | 0.09x |
| `rasp fmt` | ruff format | immich-app/immich | 0.09x |
| `rasp files` | fd | fastify/fastify | 0.10x |
| `rasp grep` | rg | clap-rs/clap | 0.10x |
| `rasp files` | fd | Textualize/textual | 0.10x |
| `rasp loc` | tokei | XAMPPRocky/tokei | 0.10x |
| `rasp grep` | rg | vuejs/docs | 0.10x |
| `rasp files` | fd | localsend/localsend | 0.11x |
| `rasp files` | fd | starship/starship | 0.11x |
| `rasp loc` | tokei | gin-gonic/gin | 0.11x |
| `rasp files` | fd | vercel/swr | 0.11x |
| `rasp files` | fd | python-poetry/poetry | 0.11x |
| `rasp files` | fd | outline/outline | 0.11x |
| `rasp files` | fd | android/nowinandroid | 0.11x |
| `rasp files` | fd | Kotlin/kotlinx.coroutines | 0.11x |
| `rasp fmt` | ruff format | facebook/react-native | 0.12x |
| `rasp grep` | rg | gin-gonic/gin | 0.12x |
| `rasp grep` | rg | android/nowinandroid | 0.12x |
| `rasp files` | fd | clap-rs/clap | 0.12x |
| `rasp files` | fd | sharkdp/fd | 0.12x |
| `rasp lint` | ruff check | BurntSushi/ripgrep | 0.12x |
| `rasp grep` | rg | fastify/fastify | 0.12x |
| `rasp files` | fd | alacritty/alacritty | 0.12x |
| `rasp grep` | rg | starship/starship | 0.12x |
| `rasp loc` | tokei | sharkdp/fd | 0.13x |
| `rasp files` | fd | onevcat/Kingfisher | 0.13x |
| `rasp files` | fd | gin-gonic/gin | 0.13x |
| `rasp grep` | rg | python-poetry/poetry | 0.13x |
| `rasp files` | fd | tokio-rs/tokio | 0.13x |
| `rasp files` | fd | ReactiveX/RxSwift | 0.13x |
| `rasp files` | fd | vitejs/vite | 0.13x |
| `rasp grep` | rg | Kotlin/kotlinx.coroutines | 0.13x |
| `rasp grep` | rg | coil-kt/coil | 0.14x |
| `rasp lint` | ruff check | jesseduffield/lazygit | 0.14x |
| `rasp fmt` | biome | vercel/next.js | 0.14x |
| `rasp files` | fd | reactjs/react.dev | 0.14x |
| `rasp files` | fd | junegunn/fzf | 0.14x |
| `rasp grep` | rg | outline/outline | 0.14x |
| `rasp grep` | rg | reactjs/react.dev | 0.14x |
| `rasp grep` | rg | Textualize/rich | 0.14x |
| `rasp files` | fd | square/retrofit | 0.14x |
| `rasp grep` | rg | sharkdp/bat | 0.14x |
| `rasp files` | fd | android/architecture-samples | 0.15x |
| `rasp loc` | tokei | android/architecture-samples | 0.15x |
| `rasp grep` | rg | excalidraw/excalidraw | 0.15x |
| `rasp grep` | rg | encode/starlette | 0.15x |
| `rasp files` | fd | tailwindlabs/tailwindcss.com | 0.15x |
| `rasp grep` | rg | square/retrofit | 0.15x |
| `rasp files` | fd | vuejs/docs | 0.15x |
| `rasp grep` | rg | psf/requests | 0.15x |
| `rasp files` | fd | encode/starlette | 0.15x |
| `rasp lint` | ruff check | encode/httpx | 0.16x |
| `rasp files` | fd | helix-editor/helix | 0.16x |
| ... | | 256 more in results JSON | |

## Toolchain size

| Tool | Source | Installed size | Transitive dependencies | Cold install | Cached install |
| --- | --- | --- | --- | --- | --- |
| prettier | npm | 11.5 MB | 0 | 2.83 s | 2.42 s |
| biome | npm | 89.3 MB | 1 | 10.49 s | 5.31 s |
| eslint | npm | 40.9 MB | 92 | 28.38 s | 17.52 s |
| oxlint | npm | 19.4 MB | 1 | 15.18 s | 7.90 s |
| knip | npm | 44.4 MB | 22 | 14.29 s | 9.52 s |
| ruff | pip | 25.2 MB | 0 | 6.79 s | 7.30 s |
| black | pip | 11.2 MB | 6 | 7.49 s | 5.99 s |
| flake8 | pip | 1.4 MB | 3 | 4.40 s | 3.18 s |
| rg | binary | 5.2 MB | 0 | 768 ms | 194 ms |
| fd | binary | 4.2 MB | 0 | 618 ms | 190 ms |
| typos | binary | 33.8 MB | 0 | 1.51 s | 796 ms |
| tokei | binary | 6.4 MB | 0 | 818 ms | 185 ms |
| rasp | binary | 73.4 MB | 0 | 1.70 s | 488 ms |

npm and pip packages are installed into a fresh directory or virtualenv; dependencies are the transitive packages beyond the tool itself. Binaries are the musl release tarballs from GitHub (tokei 12.1.2, the newest tokei release with binaries). rasp's install times download the latest published release, while its installed size is the binary benchmarked here. knip is listed for reference only: this run predates `rasp deadcode`, so knip is not counted as replaced.

## Simulated CI

Each setup installs its tools (cold: empty package cache; cached: warm cache) and then runs format check, lint and spell check, plus `rasp check` for rasp. Classic is prettier, eslint, black, flake8 and typos; modern is biome, oxlint, ruff and typos; each repo only installs and runs the tools for the languages it contains. Only repos where every setup completed are counted.

| Setup | Repos | Median cold | Median cached | Median run only | Total cold | Total cached |
| --- | --- | --- | --- | --- | --- | --- |
| classic | 78 | 64.52 s | 54.26 s | 39.15 s | 8210.14 s | 7589.81 s |
| modern | 78 | 28.27 s | 15.18 s | 1.48 s | 1693.13 s | 1058.23 s |
| rasp | 78 | 2.66 s | 1.44 s | 956 ms | 266.66 s | 172.19 s |

## rasp errors

Runs where rasp exited with an error or timed out; these repos are left out of that command's comparisons.

| Command | Repo | Status | Exit | Last stderr line |
| --- | --- | --- | --- | --- |
| `rasp lint` | Textualize/textual | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | XAMPPRocky/tokei | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | django/django | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | facebook/react-native | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | fastapi/fastapi | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | fastapi/sqlmodel | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | flutter/samples | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | go-gitea/gitea | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | helix-editor/helix | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | immich-app/immich | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | mattermost/mattermost-mobile | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | mermaid-js/mermaid | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | pydantic/pydantic | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | pypa/pip | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | sharkdp/bat | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | streamlit/streamlit | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | vercel/next.js | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp lint` | vercel/turborepo | error | 2 | rasp: attempted to set a logger after the logging system was already initialized |
| `rasp fmt` | XAMPPRocky/tokei | partial | 2 |  |
| `rasp fmt` | django/django | partial | 2 |  |
| `rasp fmt` | go-gitea/gitea | partial | 2 |  |
| `rasp fmt` | psf/black | partial | 2 | warning: $RASP_EVAL_CACHE/repos/psf__black: option `parser` is not supported and was ignored |
| `rasp fmt` | reduxjs/redux-toolkit | partial | 2 |  |
| `rasp fmt` | sharkdp/bat | partial | 2 |  |
| `rasp fmt` | sveltejs/svelte | error | 139 | timeout: the monitored command dumped core |

## Per repo

Median wall time per command; the replaced tool shown is the fastest that completed.

| Repo | Category | Code lines | Configs | check | fmt rasp | fmt best other | lint rasp | lint best other | spell rasp / typos | grep rasp / rg | files rasp / fd | loc rasp / tokei | CI cold classic / modern / rasp |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [Alamofire/Alamofire](https://github.com/Alamofire/Alamofire/tree/e2b7fd322870326a017e5612c99d66862e4256d2) | swift | 328,121 | 0 | 317 ms | 902 ms | 1.10 s (biome) | 211 ms | 257 ms (oxlint) | 1.11 s / 1.19 s | 77 ms / 13 ms | 40 ms / 10 ms | 387 ms / 499 ms | 155.19 s / 29.73 s / 4.24 s |
| [AppFlowy-IO/AppFlowy](https://github.com/AppFlowy-IO/AppFlowy/tree/8fcee27d9bd93aad4ee0191d5d8d915d6a9a4e93) | flutter | 444,975 | 0 | 278 ms | 389 ms | 1.01 s (biome) | 307 ms | 206 ms (oxlint) | 1.18 s / 2.51 s | 104 ms / 102 ms | 100 ms / 83 ms | 199 ms / 298 ms | 81.33 s / 30.91 s / 3.86 s |
| [BurntSushi/ripgrep](https://github.com/BurntSushi/ripgrep/tree/3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f) | rust | 45,840 | 0 | 97 ms | 107 ms | 58 ms (ruff format) | 84 ms | 10 ms (ruff check) | 252 ms / 306 ms | 84 ms / 7 ms | 42 ms / 8 ms | 92 ms / 82 ms | 15.57 s / 8.67 s / 2.24 s |
| [Kotlin/kotlinx.coroutines](https://github.com/Kotlin/kotlinx.coroutines/tree/8de702c6c9d4767607f43e6228825c60ae1c6841) | kotlin | 86,237 | 0 | 100 ms | 122 ms | 50 ms (ruff format) | 148 ms | 28 ms (ruff check) | 388 ms / 398 ms | 87 ms / 12 ms | 74 ms / 8 ms | 85 ms / 92 ms | 18.69 s / 8.77 s / 2.46 s |
| [ReactiveX/RxSwift](https://github.com/ReactiveX/RxSwift/tree/3e33f90c1bcd3cdea25bdb49bd4a594a50c3ab84) | swift | 130,805 | 0 | 147 ms | 307 ms | 790 ms (biome) | 246 ms | 344 ms (oxlint) | 806 ms / 705 ms | 100 ms / 55 ms | 73 ms / 10 ms | 100 ms / 192 ms | 67.60 s / 29.02 s / 3.21 s |
| [TanStack/query](https://github.com/TanStack/query/tree/cc65113e3e72b826564659d594241e283c5d5aa4) | js | 309,250 | 191 | 254 ms | 1.32 s | 2.70 s (biome) | 304 ms | 461 ms (oxlint) | 806 ms / 798 ms | 100 ms / 98 ms | 94 ms / 49 ms | 195 ms / 304 ms | 357.07 s / 31.14 s / 4.39 s |
| [Textualize/rich](https://github.com/Textualize/rich/tree/7d1483398facc2a90e7dd247cf5a355980fb2d97) | python | 54,771 | 0 | 148 ms | 343 ms | 107 ms (ruff format) | 207 ms | 199 ms (ruff check) | 400 ms / 391 ms | 86 ms / 12 ms | 44 ms / 9 ms | 88 ms / 97 ms | 21.58 s / 8.99 s / 2.80 s |
| [Textualize/textual](https://github.com/Textualize/textual/tree/f69e7d783f28bea326823a6a8d03ac7c2f4e6a18) | python | 199,053 | 1 | 196 ms | 311 ms | 204 ms (ruff format) | n/a | 287 ms (oxlint) | 1.41 s / 1.40 s | 90 ms / 48 ms | 87 ms / 9 ms | 105 ms / 387 ms | 116.71 s / 36.76 s / n/a |
| [XAMPPRocky/tokei](https://github.com/XAMPPRocky/tokei/tree/c14f744716272fadeb27a74443cdffa0af35f82f) | rust | 6,253 | 1 | 50 ms | 88 ms | n/a | n/a | n/a | 97 ms / 101 ms | 48 ms / 8 ms | 47 ms / 8 ms | 87 ms / 9 ms | 1.61 s / 1.61 s / n/a |
| [alacritty/alacritty](https://github.com/alacritty/alacritty/tree/3eb15387addf2861e07fbc02c3aa628725199333) | rust | 29,486 | 0 | 196 ms | 6.63 s | n/a | 100 ms | n/a | 3.59 s / 4.29 s | 315 ms / 285 ms | 76 ms / 9 ms | 483 ms / 494 ms | 5.80 s / 5.80 s / 12.22 s |
| [android/architecture-samples](https://github.com/android/architecture-samples/tree/ee66e1526b84c026615df032c705842b7d2a521f) | kotlin | 4,808 | 0 | 20 ms | 85 ms | n/a | 92 ms | n/a | 86 ms / 100 ms | 18 ms / 7 ms | 50 ms / 7 ms | 51 ms / 7 ms | 1.61 s / 1.61 s / 1.98 s |
| [android/nowinandroid](https://github.com/android/nowinandroid/tree/2982e63cb691ad49cd009aab43dc206fee6699c2) | kotlin | 32,577 | 0 | 106 ms | 198 ms | n/a | 200 ms | n/a | 207 ms / 285 ms | 79 ms / 9 ms | 81 ms / 9 ms | 70 ms / 83 ms | 1.79 s / 1.79 s / 2.41 s |
| [axios/axios](https://github.com/axios/axios/tree/d0b4227ce75fd93ff069aecda4b45361db4371cb) | js | 69,016 | 3 | 66 ms | 209 ms | 901 ms (biome) | 143 ms | 291 ms (oxlint) | 202 ms / 291 ms | 23 ms / 8 ms | 43 ms / 7 ms | 79 ms / 16 ms | 98.84 s / 28.67 s / 2.32 s |
| [bluesky-social/social-app](https://github.com/bluesky-social/social-app/tree/cc71349c9ff3efc78f05d964dff13d5c1a76c105) | react-native | 815,457 | 4 | 987 ms | 1.69 s | 4.59 s (biome) | 508 ms | 199 ms (oxlint) | 3.72 s / 34.39 s | 93 ms / 85 ms | 21 ms / 10 ms | 197 ms / 301 ms | n/a / 66.36 s / 8.60 s |
| [caddyserver/caddy](https://github.com/caddyserver/caddy/tree/23ef0d17ecbf79da414e48e2918886d4d1356d34) | go | 107,173 | 0 | 83 ms | 100 ms | 470 ms (biome) | 71 ms | 205 ms (oxlint) | 213 ms / 384 ms | 20 ms / 9 ms | 20 ms / 9 ms | 76 ms / 17 ms | 49.51 s / 28.24 s / 2.17 s |
| [calcom/cal.com](https://github.com/calcom/cal.com/tree/ae027bb70e694e2d2c44569f398d6cbcee0389b1) | js | 708,377 | 1 | 354 ms | 6.49 s | 303 ms (biome) | 2.59 s | 3.12 s (oxlint) | 3.03 s / 2.71 s | 197 ms / 188 ms | 101 ms / 97 ms | 314 ms / 603 ms | 577.22 s / 33.31 s / 14.16 s |
| [callstack/react-native-paper](https://github.com/callstack/react-native-paper/tree/fac35b7b020ea4617025a11f741bdc5d3c3a959f) | react-native | 98,616 | 3 | 181 ms | 1.49 s | 1.59 s (biome) | 2.51 s | 1.99 s (oxlint) | 2.60 s / 42.99 s | 201 ms / 95 ms | 47 ms / 8 ms | 103 ms / 297 ms | 461.35 s / 73.75 s / 8.47 s |
| [celery/celery](https://github.com/celery/celery/tree/0e500e09c40ad4fde502b5f3c9c45914fcee4e5c) | python | 153,409 | 1 | 100 ms | 1.61 s | 1.51 s (ruff format) | 500 ms | 419 ms (ruff check) | 386 ms / 349 ms | 22 ms / 8 ms | 19 ms / 9 ms | 25 ms / 50 ms | 89.92 s / 10.57 s / 4.30 s |
| [charmbracelet/bubbletea](https://github.com/charmbracelet/bubbletea/tree/5fa601554ac54b88b389c6a313866229d1f07bac) | go | 17,695 | 0 | 46 ms | 88 ms | n/a | 70 ms | n/a | 94 ms / 97 ms | 20 ms / 7 ms | 18 ms / 8 ms | 19 ms / 9 ms | 1.60 s / 1.60 s / 2.00 s |
| [chartjs/Chart.js](https://github.com/chartjs/Chart.js/tree/027cc91d6ef936d545bb4eb630aecf298240c02a) | js | 102,891 | 5 | 100 ms | 389 ms | 804 ms (biome) | 117 ms | 279 ms (oxlint) | 192 ms / 393 ms | 46 ms / 11 ms | 21 ms / 8 ms | 75 ms / 81 ms | 125.06 s / 28.66 s / 2.50 s |
| [clap-rs/clap](https://github.com/clap-rs/clap/tree/275db34ea9ac56b0f07bba784ab77a535bb492cc) | rust | 73,659 | 1 | 154 ms | 197 ms | n/a | 104 ms | n/a | 309 ms / 207 ms | 83 ms / 8 ms | 75 ms / 9 ms | 98 ms / 94 ms | 1.71 s / 1.71 s / 2.46 s |
| [coil-kt/coil](https://github.com/coil-kt/coil/tree/7a0dd412e27f452c515b10679bcc3c6feb4b6465) | kotlin | 44,783 | 0 | 102 ms | 154 ms | 320 ms (biome) | 120 ms | 254 ms (oxlint) | 191 ms / 474 ms | 84 ms / 12 ms | 93 ms / 8 ms | 88 ms / 81 ms | 59.18 s / 28.23 s / 2.27 s |
| [colinhacks/zod](https://github.com/colinhacks/zod/tree/e3309646b9165cffa3e0af305d9c01f6167bc2da) | js | 100,825 | 2 | 108 ms | 704 ms | 206 ms (biome) | 197 ms | 321 ms (oxlint) | 401 ms / 404 ms | 22 ms / 9 ms | 40 ms / 10 ms | 83 ms / 88 ms | 146.46 s / 28.11 s / 3.11 s |
| [date-fns/date-fns](https://github.com/date-fns/date-fns/tree/a9739fb3e5384a810e90d7376446f6d84ecc5029) | js | 108,633 | 1 | 115 ms | 486 ms | 2.01 s (biome) | 251 ms | 270 ms (oxlint) | 402 ms / 487 ms | 83 ms / 14 ms | 46 ms / 12 ms | 90 ms / 107 ms | 187.67 s / 29.95 s / 2.95 s |
| [django/django](https://github.com/django/django/tree/7045038d1c888baf7efa694770e04b04fbfbce6b) | python | 740,328 | 3 | 286 ms | 913 ms | 349 ms (biome) | n/a | 392 ms (oxlint) | 1.69 s / 1.88 s | 100 ms / 88 ms | 83 ms / 48 ms | 196 ms / 497 ms | 238.70 s / n/a / n/a |
| [drizzle-team/drizzle-orm](https://github.com/drizzle-team/drizzle-orm/tree/3bcb6a27ec1f4f1602aeeb0af2f5aec61010d72d) | js | 407,705 | 2 | 110 ms | 775 ms | 1.72 s (biome) | 245 ms | 328 ms (oxlint) | 405 ms / 492 ms | 20 ms / 10 ms | 18 ms / 8 ms | 86 ms / 102 ms | 238.41 s / 29.73 s / 3.23 s |
| [encode/httpx](https://github.com/encode/httpx/tree/e347fb5e93b91f7cf63a575f595f33db8d90fe20) | python | 24,678 | 1 | 25 ms | 81 ms | 20 ms (ruff format) | 88 ms | 14 ms (ruff check) | 88 ms / 100 ms | 17 ms / 6 ms | 17 ms / 6 ms | 19 ms / 8 ms | 20.88 s / 8.43 s / 1.98 s |
| [encode/starlette](https://github.com/encode/starlette/tree/2cbdcfb54fa54032862ba05df12b2921c897118b) | python | 19,702 | 1 | 22 ms | 92 ms | 21 ms (ruff format) | 47 ms | 14 ms (ruff check) | 111 ms / 190 ms | 48 ms / 7 ms | 41 ms / 6 ms | 69 ms / 48 ms | 28.09 s / 8.52 s / 1.97 s |
| [excalidraw/excalidraw](https://github.com/excalidraw/excalidraw/tree/0d0121807d4ba7ec50b87f70f2cfcb9dc8817a91) | js | 301,746 | 8 | 108 ms | 195 ms | 1.59 s (biome) | 296 ms | 400 ms (oxlint) | 552 ms / 671 ms | 77 ms / 11 ms | 30 ms / 8 ms | 95 ms / 101 ms | n/a / 29.84 s / 2.85 s |
| [expressjs/express](https://github.com/expressjs/express/tree/43fca52d28a422c8be48fd489cbd4f2d6152bab6) | js | 16,646 | 2 | 85 ms | 151 ms | 496 ms (biome) | 99 ms | 219 ms (oxlint) | 71 ms / 103 ms | 18 ms / 7 ms | 18 ms / 7 ms | 23 ms / 11 ms | 56.43 s / 28.00 s / 2.11 s |
| [facebook/docusaurus](https://github.com/facebook/docusaurus/tree/30c5a951c4da388c5b29107f9c9641dae108381c) | docs | 146,926 | 2 | 201 ms | 605 ms | 1.92 s (biome) | 498 ms | 306 ms (oxlint) | 1.01 s / 1.28 s | 100 ms / 84 ms | 78 ms / 46 ms | 118 ms / 199 ms | 303.10 s / 30.69 s / 4.01 s |
| [facebook/react-native](https://github.com/facebook/react-native/tree/8d7ae46ce8496dd7b2bbf7a2ba42979a12c890e9) | react-native | 852,789 | 7 | 589 ms | 1000 ms | 116 ms (ruff format) | n/a | 146 ms (ruff check) | 2.50 s / 18.90 s | 207 ms / 199 ms | 100 ms / 97 ms | 351 ms / 815 ms | 403.59 s / 60.56 s / n/a |
| [facebook/react](https://github.com/facebook/react/tree/e1dc39a000fdca480a56ed38ea9fbb25c1729037) | js | 791,482 | 15 | 483 ms | 1.20 s | 790 ms (prettier) | 401 ms | 408 ms (oxlint) | 1.40 s / 1.62 s | 101 ms / 98 ms | 88 ms / 17 ms | 293 ms / 400 ms | 197.22 s / 33.71 s / 5.18 s |
| [fastapi/fastapi](https://github.com/fastapi/fastapi/tree/fa942656050bc6f5db4b0191f8edb54cabc8a7af) | python | 149,865 | 2 | 112 ms | 407 ms | 87 ms (ruff format) | n/a | 83 ms (ruff check) | 900 ms / 299 ms | 82 ms / 15 ms | 46 ms / 9 ms | 102 ms / 202 ms | 242.33 s / 36.35 s / n/a |
| [fastapi/sqlmodel](https://github.com/fastapi/sqlmodel/tree/318bac7ad67e81a2df743cd2a5a2c196af2fe5e6) | python | 34,384 | 2 | 85 ms | 102 ms | 17 ms (ruff format) | n/a | 15 ms (ruff check) | 186 ms / 101 ms | 33 ms / 9 ms | 21 ms / 8 ms | 85 ms / 97 ms | 68.38 s / 34.71 s / n/a |
| [fastify/fastify](https://github.com/fastify/fastify/tree/87b14fe8c2320ec9cbb3c1c3e09a62f07640916f) | js | 70,816 | 2 | 72 ms | 37 ms | 605 ms (prettier) | 149 ms | 297 ms (oxlint) | 199 ms / 201 ms | 72 ms / 9 ms | 76 ms / 8 ms | 73 ms / 16 ms | 64.15 s / 28.68 s / 2.16 s |
| [felangel/bloc](https://github.com/felangel/bloc/tree/9b5cc1fefefebcab55968913a840ad223cd137a9) | flutter | 68,931 | 2 | 200 ms | 298 ms | 685 ms (biome) | 391 ms | 295 ms (oxlint) | 1.90 s / 83.61 s | 102 ms / 97 ms | 81 ms / 16 ms | 109 ms / 299 ms | 138.35 s / 111.78 s / 4.48 s |
| [flutter/samples](https://github.com/flutter/samples/tree/6e54d9000b5d39be3e29c4938a248da570579347) | flutter | 227,182 | 0 | 254 ms | 403 ms | 106 ms (ruff format) | n/a | 147 ms (ruff check) | 2.39 s / 1.10 s | 187 ms / 116 ms | 102 ms / 93 ms | 199 ms / 251 ms | 94.34 s / 36.24 s / n/a |
| [gin-gonic/gin](https://github.com/gin-gonic/gin/tree/c46982bef4e631cd6e8af239a581325625c73dcc) | go | 21,023 | 0 | 91 ms | 100 ms | n/a | 86 ms | n/a | 103 ms / 257 ms | 48 ms / 6 ms | 49 ms / 6 ms | 81 ms / 9 ms | 1.76 s / 1.76 s / 2.08 s |
| [go-gitea/gitea](https://github.com/go-gitea/gitea/tree/da51aab5ed3301c3ec5d50551dde01f5b8d91a2b) | go | 669,760 | 1 | 202 ms | 402 ms | 906 ms (biome) | n/a | 281 ms (oxlint) | 1.39 s / 1.49 s | 72 ms / 77 ms | 64 ms / 14 ms | 113 ms / 299 ms | 132.85 s / 29.86 s / n/a |
| [gohugoio/hugo](https://github.com/gohugoio/hugo/tree/5d9ab126504211538076c166bf2294d3e73f144a) | go | 254,759 | 3 | 100 ms | 418 ms | 1.40 s (biome) | 208 ms | 318 ms (oxlint) | 689 ms / 803 ms | 87 ms / 46 ms | 42 ms / 9 ms | 103 ms / 107 ms | 112.89 s / 29.70 s / 3.11 s |
| [helix-editor/helix](https://github.com/helix-editor/helix/tree/ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4) | rust | 153,327 | 0 | 221 ms | 287 ms | 84 ms (ruff format) | n/a | 82 ms (ruff check) | 699 ms / 801 ms | 99 ms / 51 ms | 92 ms / 14 ms | 101 ms / 106 ms | 80.58 s / 36.01 s / n/a |
| [honojs/hono](https://github.com/honojs/hono/tree/aa9467bcdbb4fc82e2b94c12d6d7cf2692c432d6) | js | 94,380 | 0 | 76 ms | 285 ms | 800 ms (biome) | 106 ms | 250 ms (oxlint) | 146 ms / 192 ms | 19 ms / 8 ms | 21 ms / 9 ms | 23 ms / 21 ms | 115.06 s / 28.42 s / 2.31 s |
| [hoppscotch/hoppscotch](https://github.com/hoppscotch/hoppscotch/tree/f690151d3f262c97305f87ddf141c6c39699b21e) | js | 394,505 | 18 | 197 ms | 608 ms | 1.59 s (biome) | 299 ms | 378 ms (oxlint) | 586 ms / 598 ms | 45 ms / 13 ms | 20 ms / 10 ms | 100 ms / 191 ms | 234.58 s / 29.75 s / 3.39 s |
| [immich-app/immich](https://github.com/immich-app/immich/tree/b4a369daf9d9e7b7c356e7b0f7f5434e2f1820fa) | flutter | 572,265 | 18 | 309 ms | 1.01 s | 94 ms (ruff format) | n/a | 89 ms (ruff check) | 2.11 s / 2.49 s | 202 ms / 208 ms | 148 ms / 100 ms | 387 ms / 598 ms | 162.47 s / 39.93 s / n/a |
| [infinitered/ignite](https://github.com/infinitered/ignite/tree/9433d3e7d532b8b2902f5108ae9e42d0255c1338) | react-native | 23,849 | 8 | 72 ms | 102 ms | 491 ms (biome) | 99 ms | 196 ms (oxlint) | 84 ms / 100 ms | 20 ms / 8 ms | 20 ms / 8 ms | 20 ms / 11 ms | 64.88 s / 27.97 s / 2.06 s |
| [jesseduffield/lazygit](https://github.com/jesseduffield/lazygit/tree/94f5b54d1f434b8195311b9b2a27dc7b3b5a2ac3) | go | 514,046 | 0 | 100 ms | 195 ms | 17 ms (ruff format) | 100 ms | 14 ms (ruff check) | 391 ms / 916 ms | 24 ms / 13 ms | 20 ms / 9 ms | 98 ms / 107 ms | 22.40 s / 9.24 s / 2.49 s |
| [jestjs/jest](https://github.com/jestjs/jest/tree/a47fa649a8f20e79f7740d59941e2388cfe89a51) | js | 163,450 | 4 | 100 ms | 495 ms | 1.62 s (biome) | 2.00 s | 1.70 s (oxlint) | 1.91 s / 509 ms | 85 ms / 15 ms | 42 ms / 11 ms | 97 ms / 148 ms | 316.12 s / 31.01 s / 6.21 s |
| [junegunn/fzf](https://github.com/junegunn/fzf/tree/22bf713b9a5bfebcb22c37125ee4672b1e125310) | go | 44,167 | 1 | 78 ms | 94 ms | n/a | 42 ms | n/a | 205 ms / 207 ms | 18 ms / 6 ms | 46 ms / 6 ms | 89 ms / 102 ms | 1.71 s / 1.71 s / 2.12 s |
| [kean/Nuke](https://github.com/kean/Nuke/tree/c240552c973374c25dc32dd4b8a426754449b5d3) | swift | 66,029 | 0 | 104 ms | 117 ms | n/a | 97 ms | n/a | 393 ms / 304 ms | 44 ms / 8 ms | 18 ms / 7 ms | 77 ms / 47 ms | 1.81 s / 1.81 s / 2.41 s |
| [localsend/localsend](https://github.com/localsend/localsend/tree/c9c3e3fc01fbf96a835838b067a30f51787344bc) | flutter | 189,026 | 0 | 183 ms | 192 ms | n/a | 109 ms | n/a | 691 ms / 691 ms | 97 ms / 85 ms | 89 ms / 9 ms | 103 ms / 186 ms | 2.20 s / 2.20 s / 2.87 s |
| [mattermost/mattermost-mobile](https://github.com/mattermost/mattermost-mobile/tree/e483d90b80e7ddb892767a4a647d530badcb0067) | react-native | 545,453 | 4 | 492 ms | 2.19 s | 98 ms (ruff format) | n/a | 287 ms (ruff check) | 2.70 s / 6.61 s | 200 ms / 116 ms | 193 ms / 147 ms | 600 ms / 892 ms | 524.91 s / 47.36 s / n/a |
| [mermaid-js/mermaid](https://github.com/mermaid-js/mermaid/tree/379a81594423911642be55c3917b8adc044b9c70) | js | 1,145,785 | 4 | 708 ms | 1.92 s | 150 ms (ruff format) | n/a | 82 ms (ruff check) | 32.20 s / 10.92 s | 206 ms / 199 ms | 95 ms / 86 ms | 301 ms / 711 ms | 780.44 s / 58.40 s / n/a |
| [nestjs/nest](https://github.com/nestjs/nest/tree/f91d8be8b4ea8e2d2bb1746ed9f64cd138c79722) | js | 272,842 | 14 | 108 ms | 586 ms | 1.86 s (biome) | 326 ms | 402 ms (oxlint) | 411 ms / 490 ms | 77 ms / 14 ms | 23 ms / 11 ms | 96 ms / 151 ms | 224.51 s / 29.93 s / 3.13 s |
| [nodejs/nodejs.org](https://github.com/nodejs/nodejs.org/tree/fd2e7cd4afaad569155ba7b689422648fda27c65) | docs | 75,182 | 8 | 394 ms | 803 ms | 686 ms (prettier) | 207 ms | 398 ms (oxlint) | 1.40 s / 1.42 s | 110 ms / 97 ms | 105 ms / 94 ms | 215 ms / 295 ms | 53.51 s / 32.11 s / 4.50 s |
| [nuxt/nuxt](https://github.com/nuxt/nuxt/tree/007acc4c272896fa6e76796694e00105ed074e69) | js | 220,041 | 2 | 100 ms | 824 ms | 1.93 s (biome) | 301 ms | 405 ms (oxlint) | 491 ms / 501 ms | 78 ms / 14 ms | 21 ms / 10 ms | 100 ms / 187 ms | 278.76 s / 30.02 s / 3.42 s |
| [onevcat/Kingfisher](https://github.com/onevcat/Kingfisher/tree/899f161f7eaae851b967d328e285fd5740d239e7) | swift | 32,374 | 0 | 85 ms | 105 ms | n/a | 66 ms | n/a | 153 ms / 206 ms | 76 ms / 12 ms | 72 ms / 9 ms | 94 ms / 50 ms | 1.71 s / 1.71 s / 2.11 s |
| [outline/outline](https://github.com/outline/outline/tree/9ec8babb8d2df425148f14b6779425e134430f58) | js | 412,075 | 4 | 309 ms | 918 ms | 2.42 s (biome) | 1.80 s | 4.91 s (oxlint) | 888 ms / 996 ms | 89 ms / 12 ms | 79 ms / 9 ms | 101 ms / 193 ms | 282.42 s / 35.51 s / 5.62 s |
| [pallets/flask](https://github.com/pallets/flask/tree/49943b5a94413a530761350f04e896f76e8d620e) | python | 25,768 | 4 | 75 ms | 100 ms | 20 ms (ruff format) | 94 ms | 44 ms (ruff check) | 90 ms / 100 ms | 19 ms / 7 ms | 21 ms / 7 ms | 20 ms / 10 ms | 19.26 s / 8.46 s / 2.06 s |
| [pmndrs/zustand](https://github.com/pmndrs/zustand/tree/e76346b36c1e29e4de747996748fda3b22cda6d9) | js | 15,009 | 5 | 74 ms | 92 ms | 599 ms (biome) | 101 ms | 201 ms (oxlint) | 75 ms / 101 ms | 29 ms / 8 ms | 16 ms / 6 ms | 18 ms / 8 ms | 50.76 s / 28.08 s / 2.04 s |
| [pointfreeco/swift-composable-architecture](https://github.com/pointfreeco/swift-composable-architecture/tree/6bb56dad8d624d7ffdfc8e5929cb8585c63d18f0) | swift | 76,683 | 0 | 191 ms | 197 ms | n/a | 110 ms | n/a | 403 ms / 348 ms | 48 ms / 11 ms | 42 ms / 10 ms | 96 ms / 83 ms | 1.85 s / 1.85 s / 2.60 s |
| [prometheus/prometheus](https://github.com/prometheus/prometheus/tree/dd1907f32a13abbbf594e6206514d1bf70c25c93) | go | 510,840 | 5 | 104 ms | 301 ms | 723 ms (biome) | 104 ms | 284 ms (oxlint) | 1.82 s / 1.80 s | 50 ms / 14 ms | 19 ms / 8 ms | 203 ms / 294 ms | 116.85 s / 29.99 s / 4.03 s |
| [psf/black](https://github.com/psf/black/tree/6afc958c2591bde57e9ff1c10896e8e2ff5b0dd1) | python | 133,801 | 3 | 62 ms | 1.31 s | 1.08 s (black) | 2.89 s | 1.80 s (flake8) | 202 ms / 211 ms | 21 ms / 9 ms | 19 ms / 8 ms | 64 ms / 107 ms | 16.48 s / n/a / 6.16 s |
| [psf/requests](https://github.com/psf/requests/tree/76dfda3dbbe33933fa68700320ad889a3b97aa6a) | python | 12,027 | 1 | 42 ms | 89 ms | 18 ms (ruff format) | 44 ms | 15 ms (ruff check) | 389 ms / 399 ms | 46 ms / 7 ms | 18 ms / 6 ms | 21 ms / 18 ms | 19.70 s / 8.72 s / 2.26 s |
| [pydantic/pydantic](https://github.com/pydantic/pydantic/tree/7ca24548dc4edc11b5162bd68c8cdac95261b095) | python | 239,870 | 3 | 108 ms | 219 ms | 101 ms (ruff format) | n/a | 26 ms (ruff check) | 596 ms / 704 ms | 79 ms / 17 ms | 45 ms / 11 ms | 99 ms / 151 ms | 230.16 s / 35.63 s / n/a |
| [pypa/pip](https://github.com/pypa/pip/tree/4a58567566995695d5b3ca5c7699316cc92a30c0) | python | 187,015 | 2 | 104 ms | 200 ms | 113 ms (ruff format) | n/a | 18 ms (ruff check) | 388 ms / 411 ms | 43 ms / 11 ms | 22 ms / 8 ms | 72 ms / 87 ms | 108.23 s / 35.07 s / n/a |
| [pytest-dev/pytest](https://github.com/pytest-dev/pytest/tree/40d0459c6248051c3a76e9e9760b88bf466caf1e) | python | 144,738 | 2 | 99 ms | 94 ms | 48 ms (ruff format) | 102 ms | 24 ms (ruff check) | 401 ms / 391 ms | 41 ms / 12 ms | 26 ms / 10 ms | 85 ms / 87 ms | 61.04 s / 8.76 s / 2.40 s |
| [python-poetry/poetry](https://github.com/python-poetry/poetry/tree/3e3f1827b91d1c9b11be8fe6a8bcdb59732d2bfe) | python | 82,249 | 4 | 88 ms | 173 ms | 48 ms (ruff format) | 101 ms | 19 ms (ruff check) | 201 ms / 295 ms | 79 ms / 10 ms | 77 ms / 8 ms | 80 ms / 79 ms | 55.17 s / 8.66 s / 2.26 s |
| [reactjs/react.dev](https://github.com/reactjs/react.dev/tree/3d9862bce9612a3aefb110d6e1f623e907e8bce2) | docs | 64,026 | 4 | 299 ms | 800 ms | 2.12 s (biome) | 297 ms | 301 ms (oxlint) | 448 ms / 593 ms | 89 ms / 13 ms | 74 ms / 10 ms | 98 ms / 98 ms | 96.72 s / 30.20 s / 3.54 s |
| [reduxjs/redux-toolkit](https://github.com/reduxjs/redux-toolkit/tree/53d701b699b402b5baf1bae740f7c5c82a48f171) | js | 128,348 | 16 | 85 ms | 306 ms | 1.07 s (biome) | 313 ms | 396 ms (oxlint) | 198 ms / 202 ms | 42 ms / 11 ms | 41 ms / 9 ms | 73 ms / 87 ms | 135.43 s / 28.85 s / 2.60 s |
| [remix-run/react-router](https://github.com/remix-run/react-router/tree/76e71b6e8a005d9a47e11934edb7fc95fe1e1223) | js | 222,084 | 4 | 100 ms | 390 ms | 1.70 s (biome) | 205 ms | 706 ms (oxlint) | 496 ms / 495 ms | 49 ms / 11 ms | 19 ms / 8 ms | 94 ms / 105 ms | 183.85 s / 30.09 s / 2.89 s |
| [scrapy/scrapy](https://github.com/scrapy/scrapy/tree/585bfeca02fe6a089d431439958ff8b7c7ac610c) | python | 122,875 | 1 | 76 ms | 86 ms | 40 ms (ruff format) | 100 ms | 22 ms (ruff check) | 297 ms / 300 ms | 19 ms / 9 ms | 18 ms / 8 ms | 87 ms / 51 ms | 52.39 s / 8.65 s / 2.26 s |
| [serde-rs/serde](https://github.com/serde-rs/serde/tree/0233d417233589e5429d6235cacdb93d738d543a) | rust | 33,463 | 0 | 95 ms | 101 ms | n/a | 96 ms | n/a | 198 ms / 208 ms | 96 ms / 15 ms | 96 ms / 47 ms | 98 ms / 77 ms | 1.71 s / 1.71 s / 2.19 s |
| [shadcn-ui/ui](https://github.com/shadcn-ui/ui/tree/a934a52d241f9c6648a153680ea52bd13eb924a1) | js | 766,052 | 54 | 294 ms | 998 ms | 789 ms (prettier) | 497 ms | 597 ms (oxlint) | 1.52 s / 1.51 s | 100 ms / 90 ms | 50 ms / 12 ms | 182 ms / 390 ms | 180.48 s / 32.11 s / 5.01 s |
| [sharkdp/bat](https://github.com/sharkdp/bat/tree/b6818f5a163832963cb0b9ce928c12c41956333a) | rust | 52,942 | 0 | 189 ms | 703 ms | 25.78 s (prettier) | n/a | 323 ms (oxlint) | 507 ms / 547 ms | 90 ms / 13 ms | 50 ms / 10 ms | 100 ms / 100 ms | n/a / n/a / n/a |
| [sharkdp/fd](https://github.com/sharkdp/fd/tree/d5e53849ce96ee1dd8a9a8daa50942bc820d7811) | rust | 8,691 | 0 | 87 ms | 93 ms | n/a | 75 ms | n/a | 104 ms / 112 ms | 45 ms / 9 ms | 66 ms / 8 ms | 82 ms / 10 ms | 1.62 s / 1.62 s / 2.06 s |
| [socketio/socket.io](https://github.com/socketio/socket.io/tree/be68fad6bd041cf0d7d1a10062e8eb421bacf147) | js | 252,658 | 14 | 79 ms | 693 ms | 705 ms (biome) | 110 ms | 225 ms (oxlint) | 982 ms / 1.01 s | 23 ms / 12 ms | 19 ms / 8 ms | 104 ms / 150 ms | 101.90 s / 29.12 s / 3.56 s |
| [software-mansion/react-native-reanimated](https://github.com/software-mansion/react-native-reanimated/tree/726ddce52fdb28327ab5b80df47d07df5296784b) | react-native | 324,418 | 18 | 201 ms | 1.00 s | 2.79 s (biome) | 254 ms | 613 ms (oxlint) | 2.58 s / 1.21 s | 106 ms / 100 ms | 98 ms / 84 ms | 191 ms / 307 ms | 416.60 s / 31.80 s / 5.74 s |
| [spf13/cobra](https://github.com/spf13/cobra/tree/27be41434d8149d6d08273b751ec070ad9bf6479) | go | 13,413 | 0 | 46 ms | 79 ms | n/a | 82 ms | n/a | 100 ms / 99 ms | 44 ms / 8 ms | 17 ms / 7 ms | 22 ms / 7 ms | 1.60 s / 1.60 s / 2.01 s |
| [sqlalchemy/sqlalchemy](https://github.com/sqlalchemy/sqlalchemy/tree/9f43c7299ec2aa8a73b2d98cfaaae5f0d952220b) | python | 656,951 | 1 | 187 ms | 2.40 s | 2.60 s (ruff format) | 3.40 s | 3.49 s (ruff check) | 794 ms / 1.39 s | 42 ms / 10 ms | 19 ms / 8 ms | 107 ms / 197 ms | 137.12 s / 15.77 s / 8.47 s |
| [square/okhttp](https://github.com/square/okhttp/tree/86886b5856552ad9f2a1276521b39ca8d767da8a) | kotlin | 113,843 | 0 | 101 ms | 179 ms | n/a | 146 ms | n/a | 487 ms / 399 ms | 43 ms / 9 ms | 18 ms / 9 ms | 88 ms / 87 ms | 1.91 s / 1.91 s / 2.61 s |
| [square/retrofit](https://github.com/square/retrofit/tree/83c289313688eb1b85843b6de5e4855b8a4bddc5) | kotlin | 137,264 | 0 | 158 ms | 819 ms | 1.81 s (biome) | 612 ms | 598 ms (oxlint) | 620 ms / 3.31 s | 84 ms / 13 ms | 88 ms / 13 ms | 107 ms / 204 ms | 125.03 s / 32.90 s / 3.91 s |
| [starship/starship](https://github.com/starship/starship/tree/735dc45d8c8734e2638c3fe9646a16191f09c67e) | rust | 75,498 | 1 | 195 ms | 517 ms | n/a | 100 ms | n/a | 700 ms / 294 ms | 87 ms / 11 ms | 81 ms / 9 ms | 100 ms / 106 ms | 1.80 s / 1.80 s / 3.21 s |
| [streamlit/streamlit](https://github.com/streamlit/streamlit/tree/1a87e704163ca3de8a53dc295712b60545c6e5d1) | python | 630,545 | 6 | 585 ms | 1.28 s | 118 ms (ruff format) | n/a | 100 ms (ruff check) | 1.89 s / 2.21 s | 203 ms / 111 ms | 93 ms / 49 ms | 193 ms / 545 ms | n/a / 40.62 s / n/a |
| [sveltejs/svelte](https://github.com/sveltejs/svelte/tree/5732c5a28ffa2abe51a9fe214044e9eac0405b5d) | js | 244,924 | 2 | 391 ms | n/a | 2.52 s (biome) | 619 ms | 592 ms (oxlint) | 684 ms / 688 ms | 188 ms / 148 ms | 101 ms / 92 ms | 300 ms / 503 ms | 260.07 s / 30.98 s / n/a |
| [t3-oss/create-t3-app](https://github.com/t3-oss/create-t3-app/tree/4709861f7e67a15564c0460c13e7b4b6cfcae40d) | js | 25,277 | 5 | 28 ms | 100 ms | 187 ms (biome) | 59 ms | 205 ms (oxlint) | 100 ms / 151 ms | 18 ms / 8 ms | 18 ms / 9 ms | 21 ms / 14 ms | 42.87 s / 27.73 s / 1.99 s |
| [tailwindlabs/tailwindcss.com](https://github.com/tailwindlabs/tailwindcss.com/tree/7f92c2213315c195dae583d68752da4042da3ade) | docs | 44,662 | 3 | 344 ms | 494 ms | 806 ms (prettier) | 351 ms | 407 ms (oxlint) | 692 ms / 994 ms | 95 ms / 50 ms | 95 ms / 14 ms | 100 ms / 148 ms | 52.51 s / 29.68 s / 3.58 s |
| [tokio-rs/tokio](https://github.com/tokio-rs/tokio/tree/c0187b1b035d88c25f42d1fc3e60011791ad8196) | rust | 111,468 | 0 | 107 ms | 188 ms | n/a | 101 ms | n/a | 497 ms / 695 ms | 92 ms / 36 ms | 95 ms / 12 ms | 109 ms / 106 ms | 2.20 s / 2.20 s / 2.59 s |
| [traefik/traefik](https://github.com/traefik/traefik/tree/65afa7ef5788e1bbbb4f2185d05ab6d473f06ee5) | go | 425,760 | 2 | 100 ms | 698 ms | 1.31 s (biome) | 114 ms | 222 ms (oxlint) | 1.08 s / 1.70 s | 83 ms / 15 ms | 46 ms / 9 ms | 102 ms / 207 ms | 130.29 s / 30.41 s / 3.69 s |
| [trpc/trpc](https://github.com/trpc/trpc/tree/5f78df5dc8a689833d593c1fad25422e1b9914b0) | js | 197,692 | 3 | 100 ms | 408 ms | 1.59 s (biome) | 96 ms | 693 ms (oxlint) | 393 ms / 407 ms | 73 ms / 12 ms | 50 ms / 10 ms | 86 ms / 107 ms | 194.41 s / 29.87 s / 2.70 s |
| [typeorm/typeorm](https://github.com/typeorm/typeorm/tree/a68efbacdfceca3f2b76ffcbdf7de7c1ab8b09a5) | js | 259,651 | 8 | 197 ms | 626 ms | 783 ms (prettier) | 405 ms | 401 ms (oxlint) | 404 ms / 489 ms | 80 ms / 16 ms | 44 ms / 13 ms | 100 ms / 200 ms | 120.26 s / 29.77 s / 3.33 s |
| [vapor/vapor](https://github.com/vapor/vapor/tree/0740c65b45c0dd9db20286e252d59359e4d20059) | swift | 41,772 | 0 | 85 ms | 88 ms | n/a | 71 ms | n/a | 193 ms / 193 ms | 50 ms / 8 ms | 50 ms / 9 ms | 46 ms / 13 ms | 1.70 s / 1.70 s / 2.14 s |
| [vercel/next.js](https://github.com/vercel/next.js/tree/7a59e1732a803cebe26b04451a6b94b87a85bbec) | js | 1,619,827 | 61 | 1.31 s | 4.30 s | 301 ms (ruff format) | n/a | 392 ms (ruff check) | 3.79 s / 1.43 s | 410 ms / 402 ms | 249 ms / 200 ms | 694 ms / 1.81 s | n/a / 37.18 s / n/a |
| [vercel/swr](https://github.com/vercel/swr/tree/8148ef012fd5b317d1e8ec2da4b2ca0673f63c0f) | js | 26,440 | 1 | 87 ms | 192 ms | 507 ms (biome) | 111 ms | 251 ms (oxlint) | 86 ms / 102 ms | 21 ms / 9 ms | 76 ms / 8 ms | 85 ms / 14 ms | 62.04 s / 28.04 s / 2.18 s |
| [vercel/turborepo](https://github.com/vercel/turborepo/tree/e43eabcd7920dfd268a9e06245e4031836cbc820) | docs | 1,058,295 | 104 | 682 ms | 999 ms | 207 ms (ruff format) | n/a | 203 ms (ruff check) | 3.29 s / 3.21 s | 344 ms / 293 ms | 204 ms / 105 ms | 491 ms / 1.03 s | 242.51 s / 38.96 s / n/a |
| [vitejs/vite](https://github.com/vitejs/vite/tree/2ac12eba2a23c2424092156227db8e1bef7a2c46) | js | 128,760 | 1 | 103 ms | 581 ms | 1.41 s (biome) | 100 ms | 455 ms (oxlint) | 444 ms / 496 ms | 77 ms / 16 ms | 91 ms / 12 ms | 100 ms / 110 ms | 165.66 s / 29.55 s / 2.93 s |
| [vuejs/core](https://github.com/vuejs/core/tree/ede97e29f65bf635c08136a35b2b36d0eb6eb23e) | js | 157,477 | 3 | 100 ms | 312 ms | 1.28 s (biome) | 200 ms | 316 ms (oxlint) | 299 ms / 314 ms | 46 ms / 8 ms | 45 ms / 7 ms | 87 ms / 88 ms | 142.15 s / 29.10 s / 2.61 s |
| [vuejs/docs](https://github.com/vuejs/docs/tree/f66b5825d64a722ea6abc6eaae9974aa09c0c109) | docs | 14,013 | 2 | 95 ms | 214 ms | 517 ms (biome) | 103 ms | 314 ms (oxlint) | 200 ms / 287 ms | 90 ms / 9 ms | 73 ms / 11 ms | 92 ms / 94 ms | 72.02 s / 28.30 s / 2.31 s |
| [withastro/astro](https://github.com/withastro/astro/tree/69bc31a931bbba03b0d45e2640a7801c01cab0b2) | js | 308,473 | 6 | 299 ms | 451 ms | 1.09 s (prettier) | 795 ms | 521 ms (oxlint) | 813 ms / 906 ms | 105 ms / 94 ms | 96 ms / 50 ms | 103 ms / 313 ms | 130.12 s / 31.22 s / 4.06 s |
| [withastro/docs](https://github.com/withastro/docs/tree/83d45e8deef04b641e77e1e1df98211cf85eb12f) | docs | 21,896 | 3 | 201 ms | 184 ms | 427 ms (biome) | 107 ms | 306 ms (oxlint) | 3.20 s / 3.41 s | 213 ms / 185 ms | 108 ms / 96 ms | 300 ms / 257 ms | 45.43 s / 31.32 s / 5.39 s |
