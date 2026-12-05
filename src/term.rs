// Find one word at the start of a line, following spellr's four word shapes:
// TitleCase, ALLCAPS, lowercase and uncased letters, with apostrophe groups.

fn upper(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_uppercase()
    } else {
        c.is_uppercase()
    }
}

fn lower(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_lowercase()
    } else {
        c.is_lowercase()
    }
}

pub fn other_letter(c: char) -> bool {
    !c.is_ascii() && c.is_alphabetic() && !c.is_lowercase() && !c.is_uppercase()
}

fn apostrophe(c: char) -> bool {
    c == '\'' || c == '\u{2019}'
}

pub fn scan_chars(chars: &[char], start: usize) -> usize {
    if start >= chars.len() {
        return 0;
    }
    let first = chars[start];
    if upper(first) {
        if start + 1 < chars.len() && lower(chars[start + 1]) {
            return scan_title(chars, start) - start;
        }
        return scan_upper(chars, start) - start;
    }
    if lower(first) {
        return scan_lower(chars, start) - start;
    }
    if other_letter(first) {
        return scan_other(chars, start) - start;
    }
    0
}

fn scan_lower(chars: &[char], start: usize) -> usize {
    let mut index = start;
    while index < chars.len() && lower(chars[index]) {
        index += 1;
    }
    apostrophe_groups(chars, index, true)
}

fn scan_title(chars: &[char], start: usize) -> usize {
    let mut index = start + 1;
    while index < chars.len() && lower(chars[index]) {
        index += 1;
    }
    apostrophe_groups(chars, index, true)
}

fn scan_upper(chars: &[char], start: usize) -> usize {
    let mut index = start;
    while index < chars.len() && upper(chars[index]) {
        index += 1;
    }
    let run_end = index;
    index = apostrophe_groups(chars, index, false);
    if index < chars.len() && lower(chars[index]) {
        let plural = chars[index] == 's' && (index + 1 >= chars.len() || !lower(chars[index + 1]));
        if !plural {
            if index == run_end {
                if index - start > 1 {
                    index -= 1;
                }
            } else {
                index = run_end;
            }
        }
    }
    index
}

fn scan_other(chars: &[char], start: usize) -> usize {
    let mut index = start;
    while index < chars.len() && other_letter(chars[index]) {
        index += 1;
    }
    index
}

fn apostrophe_groups(chars: &[char], from: usize, lower_case: bool) -> usize {
    let mut index = from;
    loop {
        if index >= chars.len() || !apostrophe(chars[index]) {
            break;
        }
        let start = index + 1;
        let mut stop = start;
        while stop < chars.len()
            && (if lower_case {
                lower(chars[stop])
            } else {
                upper(chars[stop])
            })
        {
            stop += 1;
        }
        if stop == start {
            break;
        }
        if stop - start == 1 {
            let only = chars[start];
            if if lower_case { only == 's' } else { only == 'S' } {
                break;
            }
        }
        index = stop;
    }
    index
}

pub fn scan_bytes(text: &[u8], start: usize) -> usize {
    let size = text.len();
    if start >= size {
        return 0;
    }
    let first = text[start];
    if upper_byte(first) {
        if start + 1 < size && lower_byte(text[start + 1]) {
            return scan_title_bytes(text, start) - start;
        }
        return scan_upper_bytes(text, start) - start;
    }
    if lower_byte(first) {
        return scan_lower_bytes(text, start) - start;
    }
    0
}

fn upper_byte(byte: u8) -> bool {
    byte.is_ascii_uppercase()
}

fn lower_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase()
}

fn scan_lower_bytes(text: &[u8], start: usize) -> usize {
    let mut index = start;
    while index < text.len() && lower_byte(text[index]) {
        index += 1;
    }
    apostrophe_groups_bytes(text, index, true)
}

fn scan_title_bytes(text: &[u8], start: usize) -> usize {
    let mut index = start + 1;
    while index < text.len() && lower_byte(text[index]) {
        index += 1;
    }
    apostrophe_groups_bytes(text, index, true)
}

fn scan_upper_bytes(text: &[u8], start: usize) -> usize {
    let mut index = start;
    while index < text.len() && upper_byte(text[index]) {
        index += 1;
    }
    let run_end = index;
    index = apostrophe_groups_bytes(text, index, false);
    if index < text.len() && lower_byte(text[index]) {
        let plural =
            text[index] == b's' && (index + 1 >= text.len() || !lower_byte(text[index + 1]));
        if !plural {
            if index == run_end {
                if index - start > 1 {
                    index -= 1;
                }
            } else {
                index = run_end;
            }
        }
    }
    index
}

fn apostrophe_groups_bytes(text: &[u8], from: usize, lower_case: bool) -> usize {
    let mut index = from;
    loop {
        if index >= text.len() || text[index] != b'\'' {
            break;
        }
        let start = index + 1;
        let mut stop = start;
        while stop < text.len()
            && (if lower_case {
                lower_byte(text[stop])
            } else {
                upper_byte(text[stop])
            })
        {
            stop += 1;
        }
        if stop == start {
            break;
        }
        if stop - start == 1 {
            let only = text[start];
            if if lower_case {
                only == b's'
            } else {
                only == b'S'
            } {
                break;
            }
        }
        index = stop;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASCII_CASES: [&str; 19] = [
        "",
        "x",
        "hello",
        "Hello",
        "HTTParty",
        "DVD",
        "DVD's",
        "don't",
        "DON'T",
        "abc123",
        "a1b2c3",
        "'",
        "a'b",
        "A'B",
        "AbcDef",
        "HTTPServer",
        "ABCs",
        "abcS",
        "x'y'z",
    ];

    #[test]
    fn byte_and_char_scanners_agree_on_ascii() {
        for case in ASCII_CASES {
            let bytes = case.as_bytes();
            let chars: Vec<char> = case.chars().collect();
            for start in 0..=chars.len() {
                assert_eq!(
                    scan_bytes(bytes, start),
                    scan_chars(&chars, start),
                    "case {case:?} at offset {start}"
                );
            }
        }
    }

    #[test]
    fn char_scanner_handles_typographic_apostrophes() {
        let chars: Vec<char> = "don\u{2019}t".chars().collect();
        assert_eq!(scan_chars(&chars, 0), 5);
    }

    #[test]
    fn char_scanner_handles_non_ascii_words() {
        let chars: Vec<char> = "caf\u{e9}".chars().collect();
        assert_eq!(scan_chars(&chars, 0), 4);
    }

    #[test]
    fn byte_scanner_stops_at_non_ascii_where_char_scanner_continues() {
        let text = "caf\u{e9}";
        let chars: Vec<char> = text.chars().collect();
        assert_eq!(scan_bytes(text.as_bytes(), 0), 3);
        assert_eq!(scan_chars(&chars, 0), 4);
    }

    #[test]
    fn char_scanner_handles_non_ascii_uppercase_and_uncased_scripts() {
        let title = "\u{c9}cole";
        let title_chars: Vec<char> = title.chars().collect();
        assert_eq!(scan_chars(&title_chars, 0), 5);
        assert_eq!(scan_bytes(title.as_bytes(), 0), 0);

        let arabic = "\u{645}\u{631}\u{62d}\u{628}\u{627}";
        let arabic_chars: Vec<char> = arabic.chars().collect();
        assert_eq!(scan_chars(&arabic_chars, 0), 5);
        assert_eq!(scan_bytes(arabic.as_bytes(), 0), 0);
    }
}
