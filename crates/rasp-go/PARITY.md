# Go parity

Report date: 2026-12-22. Reference: `gofmt` from Go 1.27.5, the version rasp pins.

## Formatter

|                                                                 | `gofmt` | `gofmt -s` |
| --------------------------------------------------------------- | ------- | ---------- |
| Files compared                                                  | 75,539  | 75,539     |
| Files gofmt formats                                             | 75,385  | 75,385     |
| Byte-identical                                                  | 75,364  | 75,364     |
| Different: gofmt is not stable, output is the fixpoint of gofmt | 21      | 21         |
| Different for another reason                                    | 0       | 0          |
| Files gofmt rejects, also rejected                              | 154     | 154        |

The files are every `.go` file of the modules listed below, plus the `src` and `test` trees of Go 1.27.5 and the input and golden files of its printer and gofmt tests.

### Differences

gofmt does not always give a stable result: on 21 files a second run of gofmt changes its own output. rasp applies the same rules until nothing changes, so a second run of rasp never changes a file. For all 21 files the output is byte-identical to gofmt applied until it settles. Example, from `pkg/sql/check.go` of cockroach v19.2.12: a doc comment whose lines are all indented is printed as a code block on the first run, and the second run reads the block as a paragraph.

### Damaged input

The same corpus with random changes to spacing, line breaks, comments, line endings and parentheses, 53,000 files over five seeds, compared with gofmt applied until it settles: no different output, no crash, and no file accepted that gofmt rejects or the reverse. On about 5% of these files gofmt prints code that it can no longer parse, or never settles. rasp leaves those files as they were, with a message. Example:

```go
var x = [
/* c */]T{}
```

gofmt prints a line break that ends the statement inside the brackets. The result is not valid Go.

rasp also leaves a file as it was when gofmt's output is valid Go with another meaning. Example:

```go
type I interface {
	m() //go:build x
	error
}
```

gofmt moves the build line to the top of the file and joins the next line to the method: `m() error`.

1.4 million runs on random token sequences: no crash and no output that a second run changes.

### Behavior that is chosen, not copied

- A file that does not parse is left as it was, with the position and message of the first syntax error. gofmt lists up to ten errors and follows `//line` directives in positions; rasp reports the first error at its real line. The message differs from gofmt on 5 of the 154 rejected files for these reasons.
- Source without a package clause is rejected, as gofmt does for a file. gofmt accepts such fragments only on standard input.
- After each change the output is parsed again and compared with the input: the token stream, the shape of the syntax tree, the set of imports and the letters of all comments must match. If they do not, the file is left as it was with a message.
- A file with more than 5,000 brackets open at the same time is left as it was, with a message. gofmt has a limit of 100,000 nested nodes.

### Speed

Same files (718 MB), 4 cores, warm file cache: `gofmt -l` 30.9 s in one process; this crate 7 to 10 s without file reads.

### Size

435 KB added to a stripped release binary with fat LTO.

### Use in rasp

`rasp fmt` formats Go in its own process and no longer downloads gofmt. `tests/go_parity.rs` compares it with the installed gofmt on the Go tree, as written and with four kinds of changed spacing, with and without `-s`.

## Vet

Reference: `go vet` of Go 1.27.5. The analyzers here are the ones that can decide something without type information. The rule for all of them: report only what is certain from the source text, so every finding is one that go vet also gives. What needs types is left out.

| Analyzer       | go vet on the corpus | Same | Missing | Extra |
| -------------- | -------------------- | ---- | ------- | ----- |
| `appends`      | 4                    | 4    | 0       | 0     |
| `assign`       | 30                   | 23   | 7       | 0     |
| `atomic`       | 14                   | 14   | 0       | 0     |
| `bools`        | 60                   | 58   | 2       | 0     |
| `buildtag`     | 24                   | 24   | 0       | 0     |
| `defers`       | 10                   | 10   | 0       | 0     |
| `directive`    | 6                    | 6    | 0       | 0     |
| `nilfunc`      | 8                    | 6    | 2       | 0     |
| `stdmethods`   | 65                   | 57   | 8       | 0     |
| `structtag`    | 47                   | 47   | 0       | 0     |
| `tests`        | 169                  | 25   | 144     | 0     |
| `unreachable`  | 275                  | 275  | 0       | 0     |
| `unusedresult` | 203                  | 192  | 11      | 0     |

The corpus is the one of the formatter. No dependencies of the compared repositories are downloaded, so the reference on it is a small driver around the analyzers that ship in Go 1.27.5: the standard library is resolved, other imports are not. Findings on a line with a type error are not compared. 24 `stdmethods` findings are at the same place with a different text, because the driver prints `invalid type` for the unresolved import and rasp prints its name.

The real `go vet` was run where everything resolves:

- `cmd/...` (248 packages) and `std` (561 packages): go vet reports nothing from these analyzers. rasp reports nothing on `cmd` and 7 `structtag` findings in `encoding/json`, because go vet skips the standard packages under `encoding/` by their import path.
- The test files of `cmd/vet` and of the analyzers: 193 findings, 169 the same, 24 missing, no difference in text. rasp also reports 184 findings in four fixtures with deliberate type errors, where go vet stops at the type error.

### Missing findings, by cause

| Cause                                                                                                                                                                         | On the corpus |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------- |
| `tests`: an example for an identifier that no direct import defines, or a member of a type that is not declared in full in the package. Most come from the unresolved imports | 128           |
| `tests`: the arguments of a fuzz target                                                                                                                                       | 16            |
| `unusedresult`: the methods `Error` and `String`, whose receiver type is not known, and functions from a dot import                                                           | 11            |
| `stdmethods`: the method set or parameter type comes from another package. Most come from the unresolved imports                                                              | 8             |
| `assign`: an index expression such as `s[0] = s[0]`. go vet skips maps, and the text does not tell a map from a slice                                                         | 7             |
| `bools`: a conversion to a type parameter or generic type, which looks like a call                                                                                            | 2             |
| `nilfunc`: a method value                                                                                                                                                     | 2             |

### Changed input

- 900 packages of the corpus with planted mistakes, shadowed names, build lines and struct tags, over four seeds: 16,324 findings the same, 237 missing, 2 extra. Both extra findings are `defers` in a planted call that does not type-check, which is code the compiler rejects.
- 265,000 runs on files with random edits: no crash, and no file that took more than a second.

### Behavior that is chosen, not copied

- Files are selected as `go build` does for the machine rasp runs on: file name suffixes, `//go:build` and `// +build` lines and the default experiments of Go 1.27.
- A package with a file that does not parse or cannot be read gives no findings. go vet stops there too.
- Only packages under a `go.mod` are checked, without `testdata`, `vendor` and directories that start with `_` or `.`, as for `./...`. The `ignore` lines of `go.mod` are not read, and files other than `.go` are not checked.

### Speed

`cmd/...` of Go 1.27.5, 1,449 files, 4 cores, the same 13 analyzers: `go vet` 14.8 s with a warm build cache, this crate 0.9 s including file reads. go vet type-checks every package first, so it does more work. The 5,869 files of Kubernetes take this crate 0.8 s.

### Size

183 KB added to a stripped release binary with fat LTO.

### Use in rasp

With a Go toolchain, `rasp lint` runs the full `go vet` as before: replacing it would lose the findings that need types. Without one it used to skip Go files; now it runs these analyzers and says in the warning that they are a part of vet. `lint_without_go_matches_go_vet` in `tests/go_parity.rs` compares them with the installed go vet on its own test files.

## Design

- The scanner, parser, printer, tab alignment, import sort, `-s` rewrites, doc comment reformatting and build constraint lines are ports of the Go 1.27.5 packages `go/scanner`, `go/parser`, `go/printer`, `text/tabwriter`, `go/ast`, `cmd/gofmt`, `go/doc/comment` and `go/build/constraint`. The vet analyzers are ports of the passes in `golang.org/x/tools/go/analysis` that ship with Go, changed to work without types. Their BSD-3-Clause notice is in `LICENSE-BSD-3-Clause`.
- Existing Rust parsers for Go were not enough: tree-sitter-go is C, and gosyn does not keep the positions and comments a formatter needs.
- There is no process, no C and no unsafe code.

## Next

Nothing is open in this scope. The analyzers left out (`printf`, `copylocks`, `lostcancel` and others) need a type checker for Go.

## Compared sources

| Module                                | Version                            | Commit          | Files |
| ------------------------------------- | ---------------------------------- | --------------- | ----- |
| `k8s.io/kubernetes`                   | v1.38.0                            | `bc998a1c03da`  | 5869  |
| `github.com/ollama/ollama`            | v0.40.25                           | `8a71c43b48a2`  | 1475  |
| `github.com/gohugoio/hugo`            | v0.172.4                           | `b4adbf220adc`  | 966   |
| `github.com/gin-gonic/gin`            | v1.12.0                            | `73726dc60679`  | 98    |
| `github.com/fatedier/frp`             | v0.72.1                            | `e5b06c767f62`  | 392   |
| `github.com/syncthing/syncthing`      | v1.30.0                            | `0945304a79d6`  | 544   |
| `github.com/junegunn/fzf`             | v0.76.0                            | `96b2a98076a6`  | 92    |
| `github.com/caddyserver/caddy/v2`     | v2.11.9                            | `0d98caea58f7`  | 389   |
| `github.com/traefik/traefik/v3`       | v3.8.3                             | `c2f95b0c0100`  | 807   |
| `github.com/prometheus/prometheus`    | v0.317.0                           | `09044a3c117f`  | 754   |
| `github.com/minio/minio`              | v0.0.0-20260212201848-7aac2a2c5b7c | `7aac2a2c5b7c`  | 893   |
| `github.com/hashicorp/terraform`      | v1.17.3                            | `ae1d170d0a48`  | 1896  |
| `github.com/jesseduffield/lazygit`    | v0.68.0                            | `3cabfd90fd2e`  | 1579  |
| `github.com/pocketbase/pocketbase`    | v0.40.6                            | `9d281ccaba65`  | 461   |
| `github.com/evanw/esbuild`            | v0.28.2                            | `609683d89297`  | 155   |
| `github.com/docker/compose/v2`        | v2.40.3                            | `49b1c1e932ae`  | 279   |
| `github.com/rclone/rclone`            | v1.76.1                            | `90b51bb9bccc`  | 1233  |
| `github.com/pingcap/tidb`             | v1.0.9                             | tag             | 1202  |
| `github.com/spf13/cobra`              | v1.10.2                            | `88b30ab89da2`  | 36    |
| `github.com/cockroachdb/cockroach`    | v19.2.12+incompatible              | tag             | 2802  |
| `github.com/hashicorp/vault`          | v1.21.4                            | `ffe7023c481d`  | 1545  |
| `github.com/hashicorp/consul`         | v1.22.7                            | `c18bcb9db1fd`  | 1964  |
| `github.com/go-gitea/gitea`           | v1.27.3                            | `146cc3eec571`  | 3013  |
| `github.com/cli/cli/v2`               | v2.108.0                           | `2f28d66fec47`  | 1022  |
| `github.com/charmbracelet/bubbletea`  | v1.3.11                            | `7752d97582d0`  | 32    |
| `github.com/docker/docker`            | v28.5.2+incompatible               | `89c5e8fd6663`  | 2044  |
| `go.etcd.io/etcd/server/v3`           | v3.7.5                             | `fa584c3d1850`  | 395   |
| `github.com/grafana/grafana`          | v5.4.5+incompatible                | tag             | 560   |
| `github.com/grafana/loki/v3`          | v3.7.11                            | `56f8c86a518e`  | 2391  |
| `github.com/hashicorp/nomad`          | v1.11.3                            | `173ab08a0210`  | 2034  |
| `istio.io/istio`                      | v1.32.2                            | `6aa211025f72`  | 2081  |
| `helm.sh/helm/v3`                     | v3.22.2                            | `408a02119cea`  | 384   |
| `github.com/derailed/k9s`             | v0.60.0                            | `04f008ac9822`  | 536   |
| `github.com/gofiber/fiber/v2`         | v2.52.16                           | `9407e6ec419f`  | 316   |
| `github.com/labstack/echo/v4`         | v4.16.6                            | `557f88b23a8c`  | 99    |
| `github.com/beego/beego/v2`           | v2.3.10                            | `939cfde380bb`  | 363   |
| `github.com/ethereum/go-ethereum`     | v1.17.11                           | `8f1cb1550562`  | 1462  |
| `github.com/golangci/golangci-lint`   | v1.64.8                            | `8b37f1416204`  | 912   |
| `github.com/argoproj/argo-cd/v2`      | v2.14.21                           | `206a6eeca509`  | 807   |
| `github.com/nektos/act`               | v0.2.99                            | `9ae6f10002ba`  | 151   |
| `github.com/v2fly/v2ray-core/v5`      | v5.57.2                            | `1d5839f89560`  | 1302  |
| `tailscale.com`                       | v1.106.7                           | `d2641f8fb862`  | 2688  |
| `github.com/AdguardTeam/AdGuardHome`  | v1.0.3                             | `7c3f460f9227`  | 471   |
| `github.com/dgraph-io/dgraph/v24`     | v24.1.9                            | `b53c5555ba6c`  | 561   |
| `github.com/milvus-io/milvus`         | v1.1.1                             | tag             | 1     |
| `github.com/influxdata/telegraf`      | v1.41.0                            | `15a441866bef`  | 2326  |
| `github.com/influxdata/influxdb`      | v1.13.2                            | `64ccba8d279e`  | 705   |
| `gorm.io/gorm`                        | v1.31.2                            | `1d6ce9952806`  | 106   |
| `github.com/aquasecurity/trivy`       | v0.77.0                            | `4443afacf0ed`  | 1646  |
| `github.com/goharbor/harbor/src`      | v0.0.0-20261221114809-3a25ef68d149 | `3a25ef68d149`  | 1617  |
| `github.com/open-policy-agent/opa`    | v1.23.3                            | `709b0ad609bf`  | 1041  |
| `github.com/nats-io/nats-server/v2`   | v2.15.4                            | `0045630c9d65`  | 258   |
| `github.com/containerd/containerd/v2` | v2.4.3                             | `4c315d1b6e22`  | 1261  |
| `github.com/seaweedfs/seaweedfs`      | v0.0.0-20261222024128-7a00b475bdb6 | `7a00b475bdb6`  | 4588  |
| `golang.org/x/tools`                  | v0.54.0                            | `840f0b128bba`  | 1326  |
| Go `src`, `test` and fixtures         | 1.27.5                             | release archive | 11609 |
