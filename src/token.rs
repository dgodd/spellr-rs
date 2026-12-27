// A word the checker did not recognise: where it is, how to show it, and
// how to replace it in its file.

use crate::file::File;
use crate::normalize::spellr_normalize;
use std::sync::Arc;

const HIGHLIGHT_RED: &str = "\x1b[1;31m";
const RESET: &str = "\x1b[0m";

/// Borrows its text and line from the file contents being checked, so an
/// unknown word costs no allocation unless a reporter keeps something.
#[derive(Clone, Debug)]
pub struct Token<'a> {
    pub text: &'a str,
    pub line_text: &'a str,
    pub line_number: usize,
    pub char_offset: usize,
    pub byte_offset: usize,
    pub absolute_byte_offset: usize,
    pub file: Arc<File>,
}

#[derive(Clone, Copy, Debug)]
pub struct Restart {
    pub line_number: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaseMethod {
    Downcase,
    Upcase,
    Capitalize,
    Itself,
}

impl Token<'_> {
    pub fn normalized(&self) -> String {
        spellr_normalize(self.text)
    }

    pub fn location_text(&self) -> String {
        format!(
            "{}:{line}:{column}",
            self.file.relative_path(),
            line = self.line_number,
            column = self.char_offset
        )
    }

    pub fn highlight(&self) -> String {
        let start = self.byte_offset;
        let len = self.text.len();
        let end = start + len;
        let before = self.line_text.get(..start).unwrap_or("");
        let picked = self.line_text.get(start..end).unwrap_or(self.text);
        let after = self.line_text.get(end..).unwrap_or("");
        format!("{before}{HIGHLIGHT_RED}{picked}{RESET}{after}")
    }

    pub fn restart(&self) -> Restart {
        Restart {
            line_number: self.line_number,
        }
    }

    pub fn replace(&self, replacement: &str) {
        self.file
            .insert(replacement, self.absolute_byte_offset, self.text.len());
    }

    pub fn case_method(&self) -> CaseMethod {
        let chars: Vec<char> = self.text.chars().collect();
        if chars.is_empty() {
            return CaseMethod::Itself;
        }
        if chars.iter().all(|c| c.is_ascii_lowercase()) {
            return CaseMethod::Downcase;
        }
        if chars.iter().all(|c| c.is_ascii_uppercase()) {
            return CaseMethod::Upcase;
        }
        if chars[0].is_ascii_uppercase() && chars[1..].iter().all(|c| c.is_ascii_lowercase()) {
            return CaseMethod::Capitalize;
        }
        CaseMethod::Itself
    }

    pub fn apply_case(&self, word: &str) -> String {
        match self.case_method() {
            CaseMethod::Downcase => word.to_lowercase(),
            CaseMethod::Upcase => word.to_uppercase(),
            CaseMethod::Capitalize => {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => {
                        format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase())
                    }
                    None => String::new(),
                }
            }
            CaseMethod::Itself => word.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn token(text: &str) -> Token<'_> {
        Token {
            text,
            line_text: text,
            line_number: 1,
            char_offset: 0,
            byte_offset: 0,
            absolute_byte_offset: 0,
            file: Arc::new(File::new(PathBuf::from("check.txt"), PathBuf::from("."))),
        }
    }

    #[test]
    fn classifies_case() {
        assert_eq!(token("word").case_method(), CaseMethod::Downcase);
        assert_eq!(token("Word").case_method(), CaseMethod::Capitalize);
        assert_eq!(token("WORD").case_method(), CaseMethod::Upcase);
        assert_eq!(token("WoRD").case_method(), CaseMethod::Itself);
        assert_eq!(
            token("\u{645}\u{631}\u{62d}\u{628}\u{627}").case_method(),
            CaseMethod::Itself
        );
    }
}
