# AGENTS.md

Working notes for agents changing this repository. User-facing docs are in
`README.md`.

## What this is

A zero-dependency Rust port of
[robotdana/spellr](https://github.com/robotdana/spellr) 0.12.0, a
source-code spell checker. `src/main.rs` is the executable and the modules
live under `src/`. `Cargo.toml` has an empty `[dependencies]` section and
must keep it.

## Build, test, check

Run these from the repository root:

```bash
cargo build --release
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
./target/release/spellr --quiet   # the repository checks itself; must exit 0
python3 bench/bench.py --synth
```

`cargo test` runs the unit tests plus the end-to-end `tests/cli.rs`; the
benchmark harness generates its synthetic corpora. Before finishing a change,
run all of the above. `target/` is gitignored;
do not commit binaries. Debug builds are not representative for timing.

## No dependencies

The port's premise is `std` only. YAML parsing, glob matching, threads,
`include_bytes!` embedding, normalisation, suggestions and the key
classifier are all in-crate. Adding a crate needs a strong reason and
changes that premise; prefer extending the existing modules.

## Data and embedding

`data/` holds the embedded files, copied from the Ruby original in
`../spellr`:

```
data/wordlists/**/*.txt          <- ../spellr/wordlists/**/*.txt
data/spellr/default_config.yml   <- ../spellr/lib/.spellr.yml
data/spellr/key_tuner/data.yml   <- ../spellr/lib/spellr/key_tuner/data.yml
```

`src/embedded.rs` embeds them uncompressed with `include_bytes!`. Rules:

- `../spellr` is the source of truth for the data. Copy changes from
  there rather than editing `data/` by hand, and commit them together.
- If an embedded file is added or removed, update the `match` in
  `src/embedded.rs`.
- `data/spellr/key_tuner/data.yml` is not in that `match`. `build.rs`
  includes `src/yaml.rs` by `#[path]`, parses the file and writes
  `CLASSIFIER` tables to `OUT_DIR`, which `src/key_tuner.rs` includes;
  keep `src/yaml.rs` free of `crate::` imports so the build script can use
  it. A test checks the tables against parsing the YAML at run time.
- `SPELLR_LIB=/path/to/tree` makes `src/paths.rs` read a disk tree
  instead, and `NaiveBayes::load` parses that tree's `data.yml`; without
  it the embedded copy and the compiled tables are used.
- Project wordlists (`.spellr_wordlists/`) and `.spellr.yml` are read from
  the checked directory, not from the binary.

## Behaviour contract

Output and exit codes must match the Ruby original, `ruby
../spellr/exe/spellr`. Diff stdout and stderr for:

- `--quiet`, normal, `--wordlist`, `--autocorrect` (stdout and the edited
  files), `--dry-run`, `--help`, `--version`, and parse errors;
- `--parallel` against `--no-parallel`, and against the reference output;
- the Ruby repository (`../spellr`), this repository, and a fixture with
  URLs, hex, keys, apostrophes, non-ASCII words and disable blocks.

Useful quirks that are easy to break:

- `min_alpha` in the key heuristic searches for a run of exactly
  `word_minimum_length` characters; it does not require the whole candidate
  to be that long. `e2mmap` and `bac1fed` must be skipped as keys.
- `spellr:disable`/`spellr:enable` state spans lines within one file pass;
  the tokenizer is reused per line with a shared disabled flag.
- Wordlist membership is cached per normalised term; removing the cache
  makes repeated text several times slower.
- `--parallel` and `--no-parallel` must produce identical output.
- `SEQUENTIAL_LETTERS_RE` matches a run as short as a lone `a` when no
  letter follows, so `a'la` yields no term; do not require three letters.
- Git ignore rules (global excludes, `.git/info/exclude`, root and nested
  `.gitignore`) are a separate group from the configured `excludes`: a path
  is skipped if either ignores it, so `!x` in a `.gitignore` cannot undo an
  exclude. Nested files are loaded as the walk enters each directory, and
  for an explicit path, from its ancestors.

## Parallel model

`--parallel` uses real threads only when there are at least 64 files, with
at most 4 workers. Each worker takes file indexes from a shared atomic
counter, builds its own reporter, and returns a `FileReport`; the main
thread merges reports in index order. `Config` and `NaiveBayes` are shared
through `Arc`, so their state must stay `Sync` (use the locks and
`OnceLock`s already in `src/wordlist.rs` and `src/key_tuner.rs`). Files are
`Arc<File>` and cache their relative path, so a token clones the `Arc`
rather than rebuilding paths. `check` calls `Reporter::begin_file` once per
file; reporters that need the file's wordlists keep them there instead of
recomputing per token.

## Hot paths

The checker is dominated by the tokenizer and the wordlist lookups. Keep
these properties when changing them:

- `LineTokenizer::next_term_range` returns a byte range; do not go back to
  allocating a `String` per candidate word.
- `paths::Library::read` returns a `Cow`, so embedded data is borrowed, not
  copied. The large english wordlist is loaded on every run.
- `wordlist::Flat` binary-searches the raw bytes in place; do not build a
  line index, count lines or validate UTF-8 on load. Indexing the 2.6 MB
  english list used to be most of a small run's time. `words()` decodes
  lazily, for suggestions only.
- Every file is matched against every language's patterns. `pattern::Glob`
  compiles plain names and `*.ext` to `==` and `ends_with`, and matches
  ASCII paths by byte; `check_one` hands the contents it read to
  `File::remember_first_line` so shebang rules do not reopen the file.
- `Token<'a>` borrows its text and line from the contents being checked, and
  `Reporter::call` returns `Option<Restart>`; a reporter copies only what it
  keeps, so `--quiet` allocates nothing per unknown word.
- `check` borrows each file's contents and only re-reads on a restart.
- Wordlists are `Arc<Wordlist>` and cache membership per normalised term;
  removing the cache makes repeated text several times slower.

## Benchmarks

Use release builds, a warm page cache, and the minimum and median of about
11 runs. `bench/bench.py` measures Rust and `ruby ../spellr/exe/spellr`
on the given directories. Current figures are
in `README.md`; do not benchmark debug builds.

## Repository map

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
| `tests/cli.rs` | end-to-end CLI tests (std only) |
| `bench/bench.py` | differential benchmark harness |
| `CHANGELOG.md` | release history from the 0.20.0 port |

## Housekeeping

- Keep `.spellr_wordlists/english.txt` sorted with `LC_ALL=C sort -u`.
  The self-check flags every new identifier or prose word; add the word
  rather than excluding files.
- Keep `cli::VERSION`, `Cargo.toml` and the README version in step
  (currently 0.20.6).
- After every change, update `CHANGELOG.md`, `README.md` and this file where
  the change affects them; do not leave the docs until release time.
- `CHANGELOG.md` version headers follow the git tags.
- No temporary scripts, corpora or instrumentation in the tree; use
  `/tmp` and clean up.
- Do not commit or push unless asked.
