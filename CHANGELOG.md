# Unreleased

- Pack the bundled wordlists, storing each word as the bytes it shares
  with the one before and the rest, with every 16th word whole, and search
  them in place: the binary shrinks from 4.3 MB to 2.5 MB at the same
  checking speed
- Score suggestions without allocating per word, reusing the Jaro-Winkler
  match flags: autocorrect and interactive runs are about 15% faster

Differences from Ruby that 0.20.6 and 0.21.0 shared, found by fuzzing
against `ruby exe/spellr` and fixed to match it:

- Tell a word's case with Unicode classes, so `Acafé` is capitalised and
  corrected to `Café`; autocorrect no longer loops forever on text such as
  `AMLEaféΣ`, where an ASCII-only test made two fixes undo each other. A
  capitalised suggestion takes the title case of its first letter (`ǅ`,
  `Ss`), as `String#capitalize` does
- End a url, a key or a hex number at a character that Ruby's
  `[[:alnum:]]` or `[[:alpha:]]` rejects, such as `‘` or `²`, rather than at
  any non-ASCII byte, and backtrack to the longest match those lookaheads
  accept, as the regexes do (`0xfa1g`, a key before `-ﬁle`, a `data:` url)
- Apply the `(?![[:alnum:]])` lookahead to `data:` urls only, not to the
  SendGrid, Hyperwallet, GTM and SHA keys; require a media type in a
  `data:` url; take `0x` hex in lower case only
- Backtrack into the last apostrophe group of an upper-case word, so
  `OS'XMLHttp` yields `OS'XML`
- Scan the text right after `spellr:enable` as a term before any skip, as
  Ruby's tokenizer does
- Strip only ASCII whitespace from a reported line, as `String#strip` does,
  keeping a leading or trailing no-break space
- Rank suggestions with the damerau-levenshtein 1.3.3 and jaro_winkler 1.7.1
  gems' own arithmetic: the gem's crossed transposition test, early stop
  and argument order, matched on 40,000 random pairs, Jaro-Winkler bit for
  bit
- Resolve the binaries `bench/bench.py` is given, which run from each corpus

# v0.21.0

- Rewrite the port in Blood 0.0.24 (std only, no packages) in place of
  Rust: the same CLI, output, exit codes and edited files in every mode,
  checked against the 0.20.6 release and the Ruby original; serial and
  parallel runs are as fast or up to 30% faster. `blood build -o
  target/spellr` builds it, `blood test` runs 82 unit and end-to-end tests,
  and the bundled data is generated into `src/embedded_data.blood` by
  `blood run spellr.tools.main`
- Treat a word added with `a` in `--interactive` as known for the rest of
  the run, as Ruby does; 0.20.6 kept reporting it
- Apply a language's `hashbangs` as `fast_ignore` does: only to files whose
  name has no `.`, with the interpreter matched as a whole word in any case,
  and never to directories; 0.20.6 also checked `.git/hooks/*.sample`
  files as shell
- Keep a symlinked file's link and mode when autocorrecting it, writing the
  target in place
- Run `blood check`, `blood lint`, `blood test` and the self-check in CI on
  Linux and macOS, and build the release tarballs with `blood build`;
  download the Blood installer outside the checkout so the self-check does
  not spell-check it

# v0.20.6

- Move to the 2024 edition: collapse nested `if let`s into let chains,
  reformat with the 2024 style, and mark a test helper's returned closure
  `use<>`

# v0.20.5

- Compile the key classifier's `data.yml` into tables at build time with a
  std-only `build.rs` instead of parsing the YAML on every run, saving about
  0.45 ms per run (a one-file run drops from 3.3 ms to 2.8 ms); a
  `SPELLR_LIB` tree's `data.yml` is still parsed at run time

# v0.20.4

- Respect `.git/info/exclude`, nested `.gitignore` files and the global
  excludes file (`core.excludesFile` or `$XDG_CONFIG_HOME/git/ignore`) when
  selecting files, as the Ruby gem's `fast_ignore` does; keep git ignore
  rules apart from the configured `excludes` so a `!` line cannot undo one
- Skip a lone `a` or `ab` before a non-letter as a sequential-letters run,
  as Ruby does, so `a'la` is no longer reported
- Search wordlists in place by byte offset instead of building a line index
  on load, and order a file's wordlists by byte length rather than line
  count; a one-file run takes about half the time
- Hash the wordlist and key-classifier caches with an in-crate FxHash instead
  of SipHash
- Compile file patterns to literal, suffix or general globs, match ASCII
  paths by byte, walk ancestor paths without allocating, and take a checked
  file's shebang line from the contents already read instead of reopening it
- Borrow each unknown word's text and line in `Token` instead of copying
  them, and return a `Restart` rather than a cloned `Token` from reporters
- Answer the url pre-check from a per-segment cache instead of scanning to
  the next whitespace at every offset
- Remember the key-character run around the tokenizer's position, so each
  word of a long identifier does not scan to the end of it again, and skip
  the key heuristic's chunk test for runs without a digit
- Describe the port, its data and its benchmarks against the Ruby original
  only
- Run the macOS CI job and build the macOS release binary on `macos-26`;
  `macos-15` jobs were left queued without a runner
- Refresh the README benchmarks: 25-41% faster than 0.20.3 on the Ruby
  repository and the synthetic corpora
- Pass reporters as `&mut dyn Reporter` instead of `&mut Box<dyn Reporter>`
- Replace the `i32` from `PatternSet::decision` with `last_match`, an
  `Option<bool>` for the polarity of the last matching rule
- Split the url matchers into `src/url.rs` and `Token` into `src/token.rs`
- Compute the key classifier's chunk features from run lengths over bytes,
  with static feature names, a `CharacterSet` enum and ASCII count arrays
  instead of `String` chunks and `HashMap`s; sum the letter-frequency
  differences in a fixed order, as the reference does, rather than in hash
  order

# v0.20.3

- Port the reference tokenizer, token-location, config, wordlist, file-list
  and suggestion cases into unit and end-to-end tests
- Cover error paths (invalid UTF-8, symlinks, unfixable autocorrect), CLI
  option forms, report merging, relative paths, Unicode scanning and the
  interactive commands
- Let the interactive reporter run from scripted answers in tests

# v0.20.2

- Speed up checking by borrowing the embedded wordlists instead of copying
  them twice, returning byte ranges from the tokenizer instead of allocating a
  `String` per word, borrowing file contents while tokenizing, and sharing one
  `Arc<File>` per path with a cached relative path
- Hand each file's wordlists to reporters once via `Reporter::begin_file`
  instead of recomputing them for every finding
- Precompile glob patterns and borrow ancestor paths during file selection
- Make project wordlist loading single-flight across the parallel workers
- Add end-to-end CLI tests in `tests/cli.rs` and byte/char scanner
  equivalence tests; generate the synthetic benchmark corpora with
  `bench/bench.py --synth`
- Tidy the option parser, language construction, report buffers, named
  constants and the shared relative-path helper

# v0.20.1

- Match the crate version in `Cargo.toml`, `cli::VERSION` and the README
- Publish release binaries for linux-amd64 and macos-arm64 on `v*` tags,
  with SHA256 checksums
- Bump `actions/checkout` to v7 for Node.js 24

# v0.20.0

- Port robotdana/spellr 0.12.0 to dependency-free Rust
- Embed the wordlists, the default config and the key classifier with
  `include_bytes!`
- Check files serially or across up to four workers, with identical output
- Implement the normal, wordlist, quiet, autocorrect and interactive reporters
- Port the naive-Bayes key heuristic and the suggestion engine

This changelog starts with the Rust port at v0.20.0. The Ruby gem's history
is at
<https://github.com/robotdana/spellr/blob/main/CHANGELOG.md>.
