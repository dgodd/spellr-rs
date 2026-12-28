# AGENTS.md

Working notes for agents changing this repository. User-facing docs are in
`README.md`.

## What this is

A port of [robotdana/spellr](https://github.com/robotdana/spellr) 0.12.0, a
source-code spell checker, written in
[Blood](https://github.com/anomalyco/blood) with `std` only. Releases up to
0.20.6 were Rust; that implementation is gone, and its behaviour is the
contract. `package.blood` names the entry (`spellr.main`), pins the compiler
(`toolchain: "0.0.24"`) and must keep having no `deps`.

## Build, test, check

Run these from the repository root:

```bash
blood check
blood lint                       # must exit 0: no warnings
blood build -o target/spellr
blood test                       # needs target/spellr for the e2e tests
./target/spellr --quiet          # the repository checks itself; must exit 0
python3 bench/bench.py --synth
```

`blood test` runs the `src/*_tests.blood` unit tests and
`src/cli_e2e_tests.blood`, which spawns `$SPELLR_BIN` or
`$PWD/target/spellr`, so rebuild before testing a CLI change. `target/` is
gitignored; do not commit binaries. `blood lint` advice is not fatal, but
keep it clean too.

## No dependencies

The port's premise is `std` only. YAML parsing, glob matching, git ignore
files, normalisation, Unicode case tables, suggestions and the key
classifier are all in-package. Adding a package needs a strong reason and
changes that premise; prefer extending the existing modules.

`main` provides `std.sys.FsSys` so `std.sys.cwd()` works, and providing a
std service backed by libc needs the FFI capability: that is the only
reason `package.blood` declares `ffi` (`symbols: ["*"]`, because the
symbols differ between macOS and Linux). No C code is involved.

## Data and embedding

`data/` holds the bundled files, copied from the Ruby original in
`../spellr`:

```
data/wordlists/**/*.txt          <- ../spellr/wordlists/**/*.txt
data/spellr/default_config.yml   <- ../spellr/lib/.spellr.yml
data/spellr/key_tuner/data.yml   <- ../spellr/lib/spellr/key_tuner/data.yml
```

- `../spellr` is the source of truth for the data. Copy changes from
  there rather than editing `data/` by hand.
- Blood has no build scripts, so `src/embedded_data.blood` (1.7 MB, raw
  string constants and a lookup by name) is generated and committed. Its
  wordlists are packed by `spellr.packed.pack`; the YAML files are not.
  After
  changing `data/`, run `blood run spellr.tools.main` and commit both; the
  `library` test fails while they disagree. The tool is part of the
  package, so the old generated file must exist for it to compile.
- `src/unicode.blood` holds `Uppercase`/`Lowercase` ranges and the
  multi-character upper-case mappings, generated from Rust's `char` methods
  (Unicode 18); std has `lower_char`, `upper_char` and `is_alphabetic`
  but not these. Regenerate only with a script outside the tree.
- The classifier's `data.yml` is parsed at start-up by
  `NaiveBayes.load`.
- `SPELLR_LIB=/path/to/tree` makes `src/library.blood` read a disk tree
  instead of the embedded data.
- Project wordlists (`.spellr_wordlists/`) and `.spellr.yml` are read from
  the checked directory, not from the binary.

## Behaviour contract

Output, exit codes and edited files must match the Ruby original, `ruby
../spellr/exe/spellr`. The Rust 0.20.6 release is a convenient fast
reference, but it differs from Ruby where `CHANGELOG.md` lists fixes; check
anything it disagrees on against Ruby. Diff stdout, stderr and exit codes
for:

- `--quiet`, normal, `--wordlist`, `--autocorrect` (stdout and the edited
  files), `--interactive` through a pty, `--dry-run`, `--help`,
  `--version`, and option and config errors;
- `--parallel` against `--no-parallel`, and against the reference output;
- the Ruby repository (`../spellr`), this repository, and a fixture with
  URLs, hex, keys, apostrophes, non-ASCII words, CRLF, invalid UTF-8,
  symlinks, shebangs, nested `.gitignore`s and disable blocks.

Ruby's default is `--parallel`, which orders output by finishing time and
can fix a symlinked file twice; compare sorted lines, or Ruby's
`--no-parallel`. Fuzzing random mixes of words, urls, keys, hex, escapes,
non-ASCII letters and disable comments against Ruby (each run under a
timeout) found most of the fixes in the changelog's latest section; it is worth repeating
after a tokenizer or suggestion change. Take expected values for tests
from Ruby itself (`Spellr::LineTokenizer`, `TERM_RE`, the gems).

Known gaps: Ruby's normaliser applies NFC (`unicode_normalize`) and Blood's
std has no normaliser, so a term whose letters include combining marks
(Hangul jamo, some Arabic and Indic sequences) can differ in `--wordlist`
output and project wordlist lookups.

Useful quirks that are easy to break:

- `min_alpha` in the key heuristic searches for a run of exactly
  `word_minimum_length` characters; it does not require the whole candidate
  to be that long. `e2mmap` and `bac1fed` must be skipped as keys.
- `spellr:disable`/`spellr:enable` state spans lines within one file pass;
  the tokenizer is reused per line with a shared disabled flag in
  `Context`, reset at the start of each pass.
- Wordlist membership is cached per normalised term in `Memo`; removing
  the cache makes repeated text several times slower.
- `--parallel` and `--no-parallel` must produce identical output.
- `SEQUENTIAL_LETTERS_RE` matches a run as short as a lone `a` when no
  letter follows, so `a'la` yields no term; do not require three letters.
- Git ignore rules (global excludes, `.git/info/exclude`, root and nested
  `.gitignore`) are a separate group from the configured `excludes`: a path
  is skipped if either ignores it, so `!x` in a `.gitignore` cannot undo an
  exclude. Nested files are loaded as the walk enters each directory, and
  for an explicit path, from its ancestors.
- `hashbangs` rules apply only to files (never ancestor directories) whose
  last path component has no `.`, matching the interpreter
  case-insensitively as a whole word on a `#!` first line.
- A word added interactively is learnt by `Memo.learn` and kept in
  `Report.added` for suggestions, so it is known for the rest of the run.
- Ruby's character classes are Unicode: `[[:upper:]]`/`[[:lower:]]` are the
  `Uppercase`/`Lowercase` properties (`spellr.unicode.is_uppercase`), and
  `[[:alnum:]]` is `Alphabetic` or `Nd` (`spellr.unicode.is_alnum`, not
  std's `is_alphanumeric`). Never treat every byte from 128 up as a
  letter; decode with `spellr.unicode.char_at`.
- Ruby's regexes backtrack. A `(?![[:alnum:]])` or `(?![[:alpha:]])`
  lookahead that fails makes the match shorter, not absent
  (`backtrack_alnum`, `skip_hex`), and `UPPER_CASE_RE` gives back letters of
  its last apostrophe group (`scan_upper`).
- `skip_and_track_enable` is falsy in Ruby, so after `spellr:enable` the
  disable check runs and the next text is scanned as a term with no skips.
- A reported line is stripped of ASCII whitespace only (`spellr.text.strip`,
  Ruby's `String#strip`); `spellr.text.trim` is Rust's Unicode trim, for the
  git, YAML and pattern code that mirrors those tools.
- Suggestions follow the gems' arithmetic, quirks included:
  `distance_chars` ports damerau-levenshtein 1.3.3's C, whose crossed
  indices read past an array (reproduced for macOS arm64, where Ruby was
  checked), and `jaro_winkler_chars` swaps to put the shorter string first,
  bonuses from 0.7 and rounds as an FMA.

## Blood pitfalls met here

- `std.sys.Fs.stat` does not follow symlinks; `spellr.file.is_file` uses
  `stat_follow_os`. The walk uses `lstat` and treats a symlink as a file.
- `std.sys.Fs.write` replaces the file, turning a symlink into a regular
  file with mode 0600; write with `spellr.file.write_in_place`.
- A `str` parameter that may be stored or returned is taken to borrow:
  take `view str` and `.clone()` what is stored.
- `fail` is reserved; `needs { … }` comes before `fails { … }`; nested
  array literals need an explicit type.
- `priv fn` on a method is file-local, so test-only helpers live in the
  `_tests.blood` file; `blood lint` warns about public functions only tests
  reach.

## Parallel model

`--parallel` forks workers only when there are at least 64 files,
`std.tasks.Tasks.width()` is above 1 and the run is not interactive, with at
most 4 workers. Each worker owns a `Worker` (its `Memo`, tokenizer
`Context` and `LineTokenizer`), takes file indexes from a shared
`std.sync.Atomic` counter and builds one `Report` per file; the main thread
merges them in index order. `Config` and `NaiveBayes` are immutable and
shared by the forks.

## Hot paths

The checker is dominated by the tokenizer and the wordlist lookups. Keep
these properties when changing them:

- `LineTokenizer.next_term` sets a byte range (`term_start`, `term_end`)
  and reuses the tokenizer's buffers; do not allocate a `str` per
  candidate word.
- `Wordlist` searches its text in place, packed (`spellr.packed.includes`)
  or plain (`spellr.wordlist.includes`); do not build a line index or
  unpack on load. The english list is used on every run. A packed search
  finds the next whole word with one `find_byte` for `!`, which starts no
  other line and no bundled word holds; keep it that way.
- `spellr.suggest.suggestions` walks a list with a reused
  `spellr.packed.Cursor`, scores bytes without copying them, keeps its
  Jaro-Winkler flags in a `Scratch`, and copies only candidates above the
  threshold: scoring a word allocates nothing.
- Every file is matched against every language's patterns. `pattern`
  compiles plain names and `*.ext` to `==` and `ends_with`; `check_one`
  hands the contents it read to the file's first line so shebang rules do
  not reopen the file.
- `Token` holds views of the text, line and file; reporters copy only what
  they keep, so `--quiet` allocates nothing per unknown word.
- `check` borrows each file's contents and only re-reads on a restart.
- `UrlFinder` caches the url pre-check per whitespace-delimited segment,
  and the key classifier caches answers per candidate.

## Benchmarks

Use `blood build` binaries, a warm page cache, and the minimum and median
of about 21 runs. `bench/bench.py` measures `target/spellr`, any
`--other label=path` binaries, and `ruby ../spellr/exe/spellr` on the
given directories. Current figures are in `README.md`.

## Repository map

| Path | What it does |
|---|---|
| `package.blood` | manifest, compiler pin, FFI capability |
| `src/main.blood` | entry point; provides the std services |
| `src/cli.blood` | argument parsing, help, dispatch |
| `src/config.blood`, `src/yaml.blood` | config merge, languages, wordlists |
| `src/file_list.blood`, `src/pattern.blood`, `src/file.blood`, `src/path.blood` | file selection, paths and reads |
| `src/gitignore.blood` | git ignore files and the global excludes file |
| `src/check.blood` | serial and parallel checking |
| `src/tokenizer.blood`, `src/term.blood`, `src/url.blood` | word scanning, url matching |
| `src/token.blood` | unknown-word tokens, highlight and replace |
| `src/report.blood` | reporters, interactive prompts and output |
| `src/wordlist.blood`, `src/normalize.blood`, `src/suggest.blood` | membership and suggestions |
| `src/key_tuner.blood` | naive-Bayes key heuristic |
| `src/text.blood`, `src/unicode.blood` | whitespace, trimming, case tables |
| `src/library.blood`, `src/embedded_data.blood`, `data/` | bundled data |
| `src/packed.blood` | the packed form of the bundled wordlists |
| `src/tools/embed.blood` | regenerates `src/embedded_data.blood` |
| `src/*_tests.blood` | unit tests; `src/cli_e2e_tests.blood` runs the binary |
| `bench/bench.py` | differential benchmark harness |
| `CHANGELOG.md` | release history from the 0.20.0 port |

## Housekeeping

- Keep `.spellr_wordlists/english.txt` sorted with `LC_ALL=C sort -u`.
  The self-check flags every new identifier or prose word; add the word
  rather than excluding files. Only generated `src/embedded_data.blood` is
  excluded, with `data/`.
- Keep `spellr.cli.VERSION`, `package.blood` and the README version in step
  (currently 0.21.1); an e2e test checks them and the CHANGELOG.
- After every change, update `CHANGELOG.md`, `README.md` and this file where
  the change affects them; do not leave the docs until release time.
- `CHANGELOG.md` version headers follow the git tags.
- No temporary scripts, corpora or instrumentation in the tree; use
  `/tmp` and clean up.
- Do not commit or push unless asked.
