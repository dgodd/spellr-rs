// A sorted list of words, read from bundled data or the project, with a
// binary-search membership test.

use crate::normalize::spellr_normalize;
use crate::paths::Library;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

pub struct Flat {
    text: Cow<'static, str>,
    offsets: Vec<usize>,
    words: OnceLock<Vec<String>>,
}

impl Flat {
    fn from_bytes(bytes: Cow<'static, [u8]>) -> Flat {
        let text = match bytes {
            Cow::Borrowed(slice) => match std::str::from_utf8(slice) {
                Ok(text) => Cow::Borrowed(text),
                Err(_) => Cow::Owned(String::from_utf8_lossy(slice).into_owned()),
            },
            Cow::Owned(vector) => match String::from_utf8(vector) {
                Ok(text) => Cow::Owned(text),
                Err(error) => Cow::Owned(String::from_utf8_lossy(error.as_bytes()).into_owned()),
            },
        };
        Flat::new(text)
    }

    fn new(text: Cow<'static, str>) -> Flat {
        let mut offsets = Vec::new();
        if !text.is_empty() {
            offsets.push(0);
            let bytes = text.as_bytes();
            for index in 0..bytes.len() {
                if bytes[index] == b'\n' && index + 1 < bytes.len() {
                    offsets.push(index + 1);
                }
            }
        }
        Flat {
            text,
            offsets,
            words: OnceLock::new(),
        }
    }

    pub fn size(&self) -> usize {
        self.offsets.len()
    }

    fn line(&self, index: usize) -> (usize, usize) {
        let start = self.offsets[index];
        let mut stop = if index + 1 < self.offsets.len() {
            self.offsets[index + 1] - 1
        } else {
            self.text.len()
        };
        while stop > start && self.text.as_bytes()[stop - 1] == b'\n' {
            stop -= 1;
        }
        while stop > start && self.text.as_bytes()[stop - 1] == b'\r' {
            stop -= 1;
        }
        (start, stop)
    }

    pub fn includes(&self, term: &str) -> bool {
        if self.offsets.is_empty() {
            return false;
        }
        let needle = term.as_bytes();
        let mut low = 0usize;
        let mut high = self.offsets.len() - 1;
        while low <= high {
            let middle = (low + high) / 2;
            let (start, stop) = self.line(middle);
            let candidate = self.text.as_bytes();
            let slice = &candidate[start..stop];
            match slice.cmp(needle) {
                std::cmp::Ordering::Equal => return true,
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => {
                    if middle == 0 {
                        return false;
                    }
                    high = middle - 1;
                }
            }
        }
        false
    }

    pub fn words(&self) -> &[String] {
        self.words.get_or_init(|| {
            let mut result = Vec::with_capacity(self.offsets.len());
            for index in 0..self.offsets.len() {
                let (start, stop) = self.line(index);
                result.push(self.text[start..stop].to_string());
            }
            result
        })
    }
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
    membership: RwLock<HashMap<String, bool>>,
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
            membership: RwLock::new(HashMap::new()),
        }
    }

    pub fn project(path: PathBuf, label: String) -> Wordlist {
        Wordlist {
            label,
            source: Source::Project { path },
            cache: Cache::Project(RwLock::new(None)),
            membership: RwLock::new(HashMap::new()),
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

    pub fn size(&self) -> usize {
        self.flat().map(|flat| flat.size()).unwrap_or(0)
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
                *write = Some(Arc::new(Flat::new(Cow::Owned(text))));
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
        assert_eq!(wordlist.size(), 0);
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
        assert_eq!(crlf.size(), 2);

        let no_newline = Flat::from_bytes(Cow::Owned(b"bar\nfoo".to_vec()));
        assert!(no_newline.includes("bar"));
        assert!(no_newline.includes("foo"));
        assert_eq!(no_newline.size(), 2);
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
}
