// How a term is compared with a wordlist: trimmed, lower-cased, and the
// typographic apostrophe folded onto the ASCII one.

use std::borrow::Cow;

pub fn spellr_normalize(term: &str) -> String {
    spellr_normalize_cow(term).into_owned()
}

pub fn spellr_normalize_cow(term: &str) -> Cow<'_, str> {
    if already_normalized(term) {
        return Cow::Borrowed(term);
    }
    let trimmed = term.trim();
    let mut result = String::with_capacity(trimmed.len());
    for c in trimmed.chars() {
        if c == '\u{2019}' {
            result.push('\'');
        } else {
            for lower in c.to_lowercase() {
                result.push(lower);
            }
        }
    }
    Cow::Owned(result)
}

fn already_normalized(term: &str) -> bool {
    let bytes = term.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let first = bytes[0];
    let last = bytes[bytes.len() - 1];
    if first <= 32 || last <= 32 || first >= 128 || last >= 128 {
        return false;
    }
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_uppercase() {
            return false;
        }
        if byte == 0xE2
            && index + 2 < bytes.len()
            && bytes[index + 1] == 0x80
            && bytes[index + 2] == 0x99
        {
            return false;
        }
        index += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_case_and_typographic_apostrophes() {
        assert_eq!(spellr_normalize("Hello"), "hello");
        assert_eq!(spellr_normalize("DVD\u{2019}s"), "dvd's");
        assert_eq!(spellr_normalize("  Caf\u{e9}  "), "caf\u{e9}");
    }

    #[test]
    fn folds_non_ascii_case() {
        assert_eq!(spellr_normalize("\u{c9}COLE"), "\u{e9}cole");
        assert_eq!(spellr_normalize("Caf\u{e9}"), "caf\u{e9}");
    }

    #[test]
    fn trims_and_folds_edges() {
        assert_eq!(spellr_normalize("   \t"), "");
        assert_eq!(spellr_normalize("\u{2019}word\u{2019}"), "'word'");
    }

    #[test]
    fn already_normal_terms_are_borrowed() {
        let term = "already";
        assert!(matches!(
            spellr_normalize_cow(term),
            std::borrow::Cow::Borrowed(_)
        ));
        assert!(matches!(
            spellr_normalize_cow("Upper"),
            std::borrow::Cow::Owned(_)
        ));
    }
}
