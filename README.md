# spellr (Rust)

A source-code spell checker, version 0.20.1, ported from
[spellr-iyi](../spellr-iyi) (itself a port of
[robotdana/spellr](https://github.com/robotdana/spellr) 0.12.0). It has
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
instead, as the iyi build does. Project `.spellr.yml` and
`.spellr_wordlists/` are always read from the directory being checked.

## Behaviour

The CLI, config merging, file selection, tokenizer, reporters, suggestion
engine and key classifier follow `spellr-iyi` line for line. Verified by
diffing stdout and stderr against the iyi binary on:

* a fixture full of URLs, hex, keys, apostrophes, non-ASCII words and
  `spellr:disable`/`spellr:enable` blocks;
* the Ruby repository's own 94 files;
* this repository's 66 files;
* a 70-file tree with `--parallel` and `--no-parallel`;
* `--wordlist` output and `--autocorrect` file contents;
* `--dry-run`, `--help`, `--version` and config errors.

`--parallel` is real (`MIN_PARALLEL_FILES = 64`, at most 4 workers), and its
output is identical to `--no-parallel`. Unlike iyi, the wordlists and the
classifier are shared by the workers rather than reloaded per worker.

Interactive checking is line-based, as in the iyi port: `a`, `s`, `h`, a
suggestion number, or `r <replacement>`.

## Data

`data/` mirrors the embedded paths from `spellr-iyi`:

```
data/wordlists/*.txt
data/wordlists/english/*.txt
data/spellr/default_config.yml
data/spellr/key_tuner/data.yml
```

The iyi build embeds these as zstd blobs; this build uses
`include_bytes!` on the source files, which removes the zstd dependency at
the cost of a slightly larger binary (~4.0 MB).

## Benchmarks

Checking with `--quiet`, warm page cache, on a macOS arm64 machine; the
minimum of 11 runs, in milliseconds (lower is better). `rust` is
`cargo build --release`, `iyi` is the release `spellr-bin`, and `ruby` is
`ruby exe/spellr` from the original tree (Ruby 4.0.9).

| Corpus | Mode | Rust | iyi | Ruby |
|---|---|---:|---:|---:|
| Ruby repo, 94 files | serial | **21.1** | 42.8 | 200.0 |
| Ruby repo, 94 files | parallel | **15.0** | 39.3 | 223.4 |
| 300 synthetic files | serial | **53.0** | 78.7 | 579.9 |
| 300 synthetic files | parallel | **26.8** | 48.3 | 318.7 |
| 1,200 synthetic files | serial | **183.4** | 235.8 | 1,983.1 |
| 1,200 synthetic files | parallel | **77.3** | 97.1 | 628.5 |

The Rust build is about 2x faster than the iyi build and 6-11x faster than
the Ruby original on these corpora; the shared wordlist cache and the
allocation-free hot normalisation path account for most of the iyi gap.

Reproduce with the included harness (release builds required):

```bash
python3 bench/bench.py \
  --corpus ruby=../spellr \
  --corpus synth300=/tmp/spellr-bench/synth300 \
  --corpus synth1200=/tmp/spellr-bench/synth1200
```

## Layout

| Path | What it does |
|---|---|
| `src/main.rs` | entry point |
| `src/cli.rs` | argument parsing, help, dispatch |
| `src/config.rs`, `src/yaml.rs` | config merge, languages, wordlists |
| `src/file_list.rs`, `src/pattern.rs`, `src/file.rs` | file selection and reads |
| `src/check.rs` | serial and parallel checking |
| `src/tokenizer.rs`, `src/term.rs` | word scanning |
| `src/report.rs` | reporters and output |
| `src/wordlist.rs`, `src/normalize.rs`, `src/suggest.rs` | membership and suggestions |
| `src/key_tuner.rs` | naive-Bayes key heuristic |
| `src/embedded.rs`, `src/paths.rs`, `data/` | bundled data |
