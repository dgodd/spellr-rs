// A sorted list of words, read from bundled data or the project, with a
// binary-search membership test over the raw bytes.

use crate::fx_hash::FxHashMap;
use crate::normalize::spellr_normalize;
use crate::paths::Library;
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

/// A sorted, newline-separated wordlist searched in place: no index is built,
/// so loading the 2.6 MB english list costs nothing until a word is looked up.
pub struct Flat {
    bytes: Cow<'static, [u8]>,
    words: OnceLock<Vec<String>>,
}

impl Flat {
    fn from_bytes(bytes: Cow<'static, [u8]>) -> Flat {
        Flat {
            bytes,
            words: OnceLock::new(),
        }
    }

    fn lines(&self) -> impl Iterator<Item = &[u8]> {
        self.bytes
            .split(|byte| *byte == b'\n')
            .map(trim_cr)
            .filter(|line| !line.is_empty())
    }

    pub fn byte_len(&self) -> usize {
        self.bytes.len()
    }

    /// Binary search over byte offsets: probe the middle byte, widen to the
    /// line holding it, and keep `low` and `high` on line boundaries.
    pub fn includes(&self, term: &str) -> bool {
        let bytes = &*self.bytes;
        let needle = term.as_bytes();
        let (mut low, mut high) = (0, bytes.len());
        while low < high {
            let middle = low + (high - low) / 2;
            let start = bytes[low..middle]
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(low, |at| low + at + 1);
            let stop = bytes[start..high]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(high, |at| start + at);
            let line = trim_cr(&bytes[start..stop]);
            let ordering = if line.is_empty() {
                std::cmp::Ordering::Less
            } else {
                line.cmp(needle)
            };
            match ordering {
                std::cmp::Ordering::Equal => return true,
                std::cmp::Ordering::Less => low = stop + 1,
                std::cmp::Ordering::Greater => high = start,
            }
        }
        false
    }

    pub fn words(&self) -> &[String] {
        self.words.get_or_init(|| {
            self.lines()
                .map(|line| String::from_utf8_lossy(line).into_owned())
                .collect()
        })
    }
}

fn trim_cr(line: &[u8]) -> &[u8] {
    let mut stop = line.len();
    while stop > 0 && line[stop - 1] == b'\r' {
        stop -= 1;
    }
    &line[..stop]
}

enum Source {
    Bundled { library: Library, relative: String },
    Project { path: PathBuf },
}

enum Cache {
    Once(OnceLock<Option<Arc<Flat>>>),
    Project(RwLock<Option<Arc<Flat>>>),
}

pub struct Wordlist {
    pub label: String,
    source: Source,
    cache: Cache,
    membership: RwLock<FxHashMap<String, bool>>,
}

impl Wordlist {
    pub fn bundled(library: &Library, relative: String) -> Wordlist {
        Wordlist {
            label: relative.clone(),
            source: Source::Bundled {
                library: library.clone(),
                relative,
            },
            cache: Cache::Once(OnceLock::new()),
            membership: RwLock::new(FxHashMap::default()),
        }
    }

    pub fn project(path: PathBuf, label: String) -> Wordlist {
        Wordlist {
            label,
            source: Source::Project { path },
            cache: Cache::Project(RwLock::new(None)),
            membership: RwLock::new(FxHashMap::default()),
        }
    }

    fn read(&self) -> Option<Cow<'static, [u8]>> {
        match &self.source {
            Source::Bundled { library, relative } => library.read(relative),
            Source::Project { path } => std::fs::read(path).ok().map(Cow::Owned),
        }
    }

    pub fn flat(&self) -> Option<Arc<Flat>> {
        match &self.cache {
            Cache::Once(cell) => cell
                .get_or_init(|| self.read().map(|bytes| Arc::new(Flat::from_bytes(bytes))))
                .clone(),
            Cache::Project(lock) => {
                if let Ok(read) = lock.read() {
                    if let Some(flat) = read.as_ref() {
                        return Some(flat.clone());
                    }
                }
                let loaded = self.read().map(|bytes| Arc::new(Flat::from_bytes(bytes)));
                if let Ok(mut write) = lock.write() {
                    if let Some(flat) = write.as_ref() {
                        // Another thread loaded it while this one read the file.
                        return Some(flat.clone());
                    }
                    *write = loaded.clone();
                }
                loaded
            }
        }
    }

    pub fn byte_len(&self) -> usize {
        self.flat().map(|flat| flat.byte_len()).unwrap_or(0)
    }

    pub fn includes_normalized(&self, term: &str) -> bool {
        if let Ok(cache) = self.membership.read() {
            if let Some(answer) = cache.get(term) {
                return *answer;
            }
        }
        let answer = self.flat().map(|flat| flat.includes(term)).unwrap_or(false);
        if let Ok(mut cache) = self.membership.write() {
            cache.insert(term.to_string(), answer);
        }
        answer
    }

    pub fn add_word(&self, term: &str) -> std::io::Result<()> {
        let normalized = spellr_normalize(term);
        let Source::Project { path } = &self.source else {
            return Ok(());
        };
        let mut words: Vec<String> = std::fs::read(path)
            .map(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if let Err(index) = words.binary_search(&normalized) {
            words.insert(index, normalized);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut text = words.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        std::fs::write(path, &text)?;
        if let Cache::Project(lock) = &self.cache {
            if let Ok(mut write) = lock.write() {
                *write = Some(Arc::new(Flat::from_bytes(Cow::Owned(text.into_bytes()))));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_dir;

    #[test]
    fn a_missing_wordlist_contains_nothing() {
        let path = temp_dir("wordlist-missing").join("wordlist");
        let wordlist = Wordlist::project(path, "test".to_string());
        assert!(!wordlist.includes_normalized("bar"));
        assert_eq!(wordlist.byte_len(), 0);
    }

    #[test]
    fn membership_is_normalised_and_cached() {
        let dir = temp_dir("wordlist-membership");
        let path = dir.join("wordlist");
        std::fs::write(&path, "bar\nfoo\n").expect("write the wordlist");
        let wordlist = Wordlist::project(path, "test".to_string());
        for _ in 0..2 {
            assert!(wordlist.includes_normalized("bar"));
            assert!(wordlist.includes_normalized(&spellr_normalize("BAR")));
            assert!(!wordlist.includes_normalized("baz"));
            assert!(!wordlist.includes_normalized(&spellr_normalize("BAZ")));
        }
    }

    #[test]
    fn adding_creates_the_file_and_keeps_it_sorted() {
        let dir = temp_dir("wordlist-add");
        let path = dir.join("nested").join("wordlist");
        let wordlist = Wordlist::project(path.clone(), "test".to_string());
        wordlist.add_word("zzz").expect("add zzz");
        wordlist.add_word("aaa").expect("add aaa");
        wordlist.add_word("MMM").expect("add MMM");
        assert_eq!(
            std::fs::read_to_string(&path).expect("read the wordlist"),
            "aaa\nmmm\nzzz\n"
        );
        assert!(wordlist.includes_normalized("mmm"));
    }

    #[test]
    fn flat_membership_handles_crlf_and_missing_trailing_newline() {
        let crlf = Flat::from_bytes(Cow::Owned(b"bar\r\nfoo\r\n".to_vec()));
        assert!(crlf.includes("bar"));
        assert!(crlf.includes("foo"));
        assert!(!crlf.includes("baz"));
        assert_eq!(crlf.words(), ["bar", "foo"]);

        let no_newline = Flat::from_bytes(Cow::Owned(b"bar\nfoo".to_vec()));
        assert!(no_newline.includes("bar"));
        assert!(no_newline.includes("foo"));
        assert_eq!(no_newline.words(), ["bar", "foo"]);
    }

    #[test]
    fn flat_membership_assumes_sorted_input() {
        // `includes` binary-searches the lines, so wordlists must be sorted.
        let flat = Flat::from_bytes(Cow::Owned(b"bar\nfoo\nzoo\n".to_vec()));
        assert!(flat.includes("bar"));
        assert!(flat.includes("foo"));
        assert!(flat.includes("zoo"));
        assert!(!flat.includes("qux"));
    }

    #[test]
    fn flat_membership_finds_every_word_and_nothing_between() {
        let words: Vec<String> = (0..500).map(|index| format!("w{:04}", index * 2)).collect();
        for text in [
            words.join("\n"),
            words.join("\n") + "\n",
            words.join("\r\n") + "\r\n",
        ] {
            let flat = Flat::from_bytes(Cow::Owned(text.into_bytes()));
            for index in 0..1000 {
                let term = format!("w{index:04}");
                assert_eq!(flat.includes(&term), index % 2 == 0, "{term}");
            }
            for absent in ["", "a", "w", "w00000", "w0998x", "x", "\u{e9}"] {
                assert!(!flat.includes(absent), "{absent:?}");
            }
            assert_eq!(flat.words().len(), 500);
        }
    }

    #[test]
    fn flat_membership_handles_blank_and_single_lines() {
        let leading_blank = Flat::from_bytes(Cow::Owned(b"\n\nbar\nfoo\n".to_vec()));
        assert!(leading_blank.includes("bar"));
        assert!(leading_blank.includes("foo"));
        assert!(!leading_blank.includes(""));
        assert_eq!(leading_blank.words(), ["bar", "foo"]);

        let single = Flat::from_bytes(Cow::Owned(b"word".to_vec()));
        assert!(single.includes("word"));
        assert!(!single.includes("wo"));
        assert!(!single.includes("words"));

        let empty = Flat::from_bytes(Cow::Owned(Vec::new()));
        assert!(!empty.includes("anything"));
        assert!(empty.words().is_empty());
    }

    #[test]
    fn the_embedded_english_list_is_searchable() {
        let library = Library::Embedded;
        let wordlist = Wordlist::bundled(&library, library.wordlist("english"));
        let flat = wordlist.flat().expect("the english wordlist is embedded");
        let words = flat.words();
        assert!(words.len() > 200_000);
        for word in words
            .iter()
            .step_by(997)
            .chain([&words[0], &words[words.len() - 1]])
        {
            assert!(flat.includes(word), "{word}");
        }
        assert!(!flat.includes("zzzzzzzzzzzz"));
    }
}
