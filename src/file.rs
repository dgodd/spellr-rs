// A file under the spell check: its path, and the reads and writes the
// tokenizer and autocorrector need.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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

    pub fn first_line(&self) -> Option<String> {
        self.first_line
            .get_or_init(|| {
                if !self.path.exists() {
                    return None;
                }
                let handle = std::fs::File::open(&self.path).ok()?;
                let mut buffer = Vec::with_capacity(256);
                let _ = handle.take(256).read_to_end(&mut buffer);
                let at = buffer.iter().position(|byte| *byte == b'\n');
                let line = match at {
                    Some(index) => &buffer[..index],
                    None => &buffer[..],
                };
                Some(String::from_utf8_lossy(line).into_owned())
            })
            .clone()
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
        assert_eq!(file.first_line().as_deref(), Some("#!/usr/bin/env ruby"));
        std::fs::write(&path, "changed\n").expect("rewrite the fixture");
        assert_eq!(file.first_line().as_deref(), Some("#!/usr/bin/env ruby"));
    }

    #[test]
    fn first_line_handles_crlf_and_a_missing_newline() {
        let dir = temp_dir("file-first-line-crlf");
        let crlf = dir.join("crlf");
        std::fs::write(&crlf, "#!ruby\r\nbody\n").expect("write the fixture");
        let line = File::new(crlf, dir.clone()).first_line().unwrap();
        assert!(line.starts_with("#!ruby"), "first line: {line:?}");

        let plain = dir.join("plain");
        std::fs::write(&plain, "#!ruby").expect("write the fixture");
        assert_eq!(
            File::new(plain, dir).first_line().as_deref(),
            Some("#!ruby")
        );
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
