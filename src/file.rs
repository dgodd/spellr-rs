// A file under the spell check: its path, and the reads and writes the
// tokenizer and autocorrector need.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// How much of a file is read to find a shebang line.
const FIRST_LINE_LIMIT: usize = 256;

#[derive(Debug)]
pub struct File {
    path: PathBuf,
    pwd: PathBuf,
    cached_relative_path: OnceLock<String>,
    first_line: OnceLock<Option<String>>,
}

impl File {
    pub fn new(path: PathBuf, pwd: PathBuf) -> File {
        File {
            path,
            pwd,
            cached_relative_path: OnceLock::new(),
            first_line: OnceLock::new(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn relative_path(&self) -> &str {
        self.cached_relative_path
            .get_or_init(|| relative_path(&self.path, &self.pwd))
    }

    pub fn read(&self) -> Option<String> {
        std::fs::read(&self.path)
            .ok()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The start of the file's first line, for shebang rules; read once.
    pub fn first_line(&self) -> Option<&str> {
        self.first_line
            .get_or_init(|| {
                let handle = std::fs::File::open(&self.path).ok()?;
                let mut buffer = Vec::with_capacity(FIRST_LINE_LIMIT);
                let _ = handle
                    .take(FIRST_LINE_LIMIT as u64)
                    .read_to_end(&mut buffer);
                Some(first_line_of(&buffer))
            })
            .as_deref()
    }

    /// Record the first line from contents already read, so checking the
    /// file's languages does not open it again.
    pub fn remember_first_line(&self, contents: &[u8]) {
        let head = &contents[..contents.len().min(FIRST_LINE_LIMIT)];
        let _ = self.first_line.set(Some(first_line_of(head)));
    }

    /// Replace `byte_len` bytes at `byte_start` with `replacement`.
    pub fn insert(&self, replacement: &str, byte_start: usize, byte_len: usize) {
        let Ok(mut body) = std::fs::read(&self.path) else {
            return;
        };
        let stop = (byte_start + byte_len).min(body.len());
        let start = byte_start.min(body.len());
        body.splice(start..stop, replacement.bytes());
        let _ = std::fs::write(&self.path, &body);
    }
}

pub fn relative_path(path: &Path, root: &Path) -> String {
    let full = path.to_string_lossy();
    let mut base = root.to_string_lossy().into_owned();
    while base.len() > 1 && base.ends_with('/') {
        base.pop();
    }
    let prefix = format!("{base}/");
    if full.starts_with(&prefix) {
        full[prefix.len()..].to_string()
    } else if full == base {
        ".".to_string()
    } else {
        full.into_owned()
    }
}

fn first_line_of(head: &[u8]) -> String {
    let line = match head.iter().position(|byte| *byte == b'\n') {
        Some(index) => &head[..index],
        None => head,
    };
    String::from_utf8_lossy(line).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_dir;

    #[test]
    fn first_line_is_memoized() {
        let dir = temp_dir("file-first-line");
        let path = dir.join("script.rb");
        std::fs::write(&path, "#!/usr/bin/env ruby\nbody\n").expect("write the fixture");
        let file = File::new(path.clone(), dir);
        assert_eq!(file.first_line(), Some("#!/usr/bin/env ruby"));
        std::fs::write(&path, "changed\n").expect("rewrite the fixture");
        assert_eq!(file.first_line(), Some("#!/usr/bin/env ruby"));
    }

    #[test]
    fn a_remembered_first_line_matches_a_read_one() {
        let dir = temp_dir("file-first-line-remembered");
        let long = format!("#!/usr/bin/env ruby {}\nbody\n", "x".repeat(400));
        for body in [
            "#!/usr/bin/env ruby\nbody\n",
            "no newline",
            "",
            long.as_str(),
        ] {
            let path = dir.join("script");
            std::fs::write(&path, body).expect("write the fixture");
            let read = File::new(path.clone(), dir.clone());
            let remembered = File::new(path, dir.clone());
            remembered.remember_first_line(body.as_bytes());
            std::fs::write(remembered.path(), "changed\n").expect("rewrite the fixture");
            assert_eq!(
                remembered.first_line(),
                Some(&body[..body.find('\n').unwrap_or(body.len()).min(256)])
            );
            std::fs::write(read.path(), body).expect("restore the fixture");
            assert_eq!(read.first_line(), remembered.first_line());
        }
        let missing = File::new(dir.join("missing"), dir);
        assert_eq!(missing.first_line(), None);
    }

    #[test]
    fn first_line_handles_crlf_and_a_missing_newline() {
        let dir = temp_dir("file-first-line-crlf");
        let crlf = dir.join("crlf");
        std::fs::write(&crlf, "#!ruby\r\nbody\n").expect("write the fixture");
        let file = File::new(crlf, dir.clone());
        let line = file.first_line().unwrap();
        assert!(line.starts_with("#!ruby"), "first line: {line:?}");

        let plain = dir.join("plain");
        std::fs::write(&plain, "#!ruby").expect("write the fixture");
        assert_eq!(File::new(plain, dir).first_line(), Some("#!ruby"));
    }

    #[test]
    fn relative_path_of_the_root_is_dot() {
        let dir = temp_dir("file-relative-root");
        assert_eq!(File::new(dir.clone(), dir).relative_path(), ".");
    }

    #[test]
    fn relative_path_ignores_a_trailing_slash_on_the_root() {
        let dir = temp_dir("file-relative-slash");
        let root = PathBuf::from(format!("{}/", dir.display()));
        let file = File::new(dir.join("foo"), root);
        assert_eq!(file.relative_path(), "foo");
    }
}
