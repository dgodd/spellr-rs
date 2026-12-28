# spellr (Rust)

A source-code spell checker, version 0.20.5, ported from
[robotdana/spellr](https://github.com/robotdana/spellr) 0.12.0. It has
**no crate dependencies**; everything is `std`.

## Build and run

```bash
cargo build --release
./target/release/spellr --quiet
./target/release/spellr --help
cargo test
```

The binary is self-contained: the wordlists, the default config and the
classifier training data are compiled in. Moving the binary needs nothing
beside it.

Set `SPELLR_LIB=/path/to/tree` to read `wordlists/` and `spellr/` from disk
instead. Project `.spellr.yml` and
`.spellr_wordlists/` are always read from the directory being checked.

## Behaviour

The CLI, config merging, file selection, tokenizer, reporters, suggestion
engine and key classifier follow the Ruby original. Verified with
`cargo test` — unit and end-to-end CLI tests covering token shapes and
locations, config validation, file selection, suggestions, report merging,
Unicode and the interactive commands — and by diffing stdout and stderr
against a reference build on:

* a fixture full of URLs, hex, keys, apostrophes, non-ASCII words and
  `spellr:disable`/`spellr:enable` blocks;
* the Ruby repository's own 94 files;
* this repository's 66 files;
* a 70-file tree with `--parallel` and `--no-parallel`;
* `--wordlist` output and `--autocorrect` file contents;
* `--dry-run`, `--help`, `--version` and config errors.

File selection honours the same git ignore sources as the Ruby gem's
`fast_ignore` 0.17: the global excludes file (`core.excludesFile`, else
`$XDG_CONFIG_HOME/git/ignore`), `.git/info/exclude`, the root `.gitignore`
and every nested `.gitignore`, scoped to its directory. `[includeIf]`
sections of git config are not followed.

`--parallel` is real (`MIN_PARALLEL_FILES = 64`, at most 4 workers), and its
output is identical to `--no-parallel`. The wordlists and the classifier
are shared by the workers rather than reloaded per worker.

Interactive checking is line-based: `a`, `s`, `h`, a
suggestion number, or `r <replacement>`.

## Data

`data/` holds the embedded files, copied from the Ruby original
(`wordlists/`, `lib/.spellr.yml` and `lib/spellr/key_tuner/data.yml`):

```
data/wordlists/*.txt
data/wordlists/english/*.txt
data/spellr/default_config.yml
data/spellr/key_tuner/data.yml
```

They are embedded uncompressed with `include_bytes!`, which needs no
decompression dependency at the cost of a larger binary (~4.0 MB). The
exception is `data.yml`: `build.rs` parses it with the crate's own YAML
reader and compiles it into tables in the binary, so a run does not parse
it on start-up. With `SPELLR_LIB` set, the tree's `data.yml` is parsed at
run time instead.

## Benchmarks

Checking with `--quiet`, warm page cache, on a macOS arm64 machine; the
minimum of 21 runs, in milliseconds (lower is better). `rust` is
`cargo build --release`, and `ruby` is
`ruby exe/spellr` from the original tree (Ruby 4.0.9).

| Corpus | Mode | Rust | Ruby |
|---|---|---:|---:|
| Ruby repo, 94 files | serial | **11.6** | 197.4 |
| Ruby repo, 94 files | parallel | **7.2** | 224.2 |
| 300 synthetic files | serial | **14.1** | 169.1 |
| 300 synthetic files | parallel | **8.9** | 221.3 |
| 1,200 synthetic files | serial | **45.6** | 357.0 |
| 1,200 synthetic files | parallel | **26.3** | 290.5 |

The Ruby figures are from the 0.20.3 measurements, where Rust was 17.4,
12.1, 23.8, 14.2, 74.2 and 35.0 ms on the same rows; against them the Rust
build is roughly 8-31x faster. Borrowing the embedded wordlists and
searching them in place, returning byte ranges from the tokenizer,
borrowing file contents and tokens, and compiling file patterns are the
main optimisations.

Reproduce with the included harness (release builds required). `--synth`
generates the 300- and 1,200-file trees in a temporary directory:

```bash
python3 bench/bench.py --synth
```

## Layout

| Path | What it does |
|---|---|
| `src/main.rs` | entry point |
| `src/cli.rs` | argument parsing, help, dispatch |
| `src/config.rs`, `src/yaml.rs` | config merge, languages, wordlists |
| `src/file_list.rs`, `src/pattern.rs`, `src/file.rs` | file selection and reads |
| `src/gitignore.rs` | git ignore files and the global excludes file |
| `src/check.rs` | serial and parallel checking |
| `src/tokenizer.rs`, `src/term.rs`, `src/url.rs` | word scanning, url matching |
| `src/token.rs` | unknown-word tokens, highlight and replace |
| `src/report.rs` | reporters and output |
| `src/wordlist.rs`, `src/normalize.rs`, `src/suggest.rs` | membership and suggestions |
| `src/fx_hash.rs` | fast hasher for the membership caches |
| `src/key_tuner.rs` | naive-Bayes key heuristic |
| `build.rs` | compiles `data.yml` into the classifier tables |
| `src/embedded.rs`, `src/paths.rs`, `data/` | bundled data |
| `tests/cli.rs` | end-to-end CLI tests |
| `bench/bench.py` | differential benchmark harness |
