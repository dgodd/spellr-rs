// Walk a line for the tokens that look like words, skipping the shapes that
// are not words: urls, keys, hex, escapes and spellr's own controls.

use crate::config::Config;
use crate::file::File;
use crate::key_tuner::NaiveBayes;
use crate::normalize::{spellr_normalize, spellr_normalize_cow};
use crate::term::{scan_bytes, scan_chars};
use crate::wordlist::Wordlist;
use std::cell::Cell;
use std::ops::Range;
use std::sync::Arc;

const URL_LOOKAHEAD: usize = 1024;
const KEY_MAX_LENGTH: usize = 200;
const HIGHLIGHT_RED: &str = "\x1b[1;31m";
const RESET: &str = "\x1b[0m";

pub fn line_disabled(line: &str) -> bool {
    line.contains("spellr:disable-line") || line.contains("spellr:disable:line")
}

#[derive(Clone, Debug)]
pub struct Token {
    pub text: String,
    pub line_text: String,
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

impl Token {
    pub fn normalized(&self) -> String {
        spellr_normalize(&self.text)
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
        let picked = self.line_text.get(start..end).unwrap_or(&self.text);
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

pub struct LineTokenizer<'a> {
    line: &'a str,
    bytes: &'a [u8],
    ascii: bool,
    chars: Vec<char>,
    char_to_byte: Vec<usize>,
    byte_to_char: Vec<usize>,
    byte_pos: usize,
    disabled: &'a Cell<bool>,
    config: &'a Config,
    bayes: &'a NaiveBayes,
    skip_key: bool,
}

impl<'a> LineTokenizer<'a> {
    pub fn new(
        line: &'a str,
        config: &'a Config,
        bayes: &'a NaiveBayes,
        skip_key: bool,
        disabled: &'a Cell<bool>,
    ) -> LineTokenizer<'a> {
        let bytes = line.as_bytes();
        let ascii = bytes.iter().all(|byte| *byte < 128);
        let mut chars = Vec::new();
        let mut char_to_byte = Vec::new();
        let mut byte_to_char = Vec::new();
        if !ascii {
            chars = line.chars().collect();
            char_to_byte.reserve(chars.len() + 1);
            char_to_byte.push(0);
            byte_to_char = vec![0; bytes.len() + 1];
            let mut byte_index = 0;
            for (char_index, c) in chars.iter().enumerate() {
                let len = c.len_utf8();
                for offset in 0..len {
                    byte_to_char[byte_index + offset] = char_index;
                }
                byte_index += len;
                char_to_byte.push(byte_index);
            }
            byte_to_char[byte_index] = chars.len();
        }
        LineTokenizer {
            line,
            bytes,
            ascii,
            chars,
            char_to_byte,
            byte_to_char,
            byte_pos: 0,
            disabled,
            config,
            bayes,
            skip_key,
        }
    }

    pub fn disabled(&self) -> bool {
        self.disabled.get()
    }

    pub fn eos(&self) -> bool {
        self.byte_pos >= self.bytes.len()
    }

    fn char_index(&self) -> usize {
        if self.ascii {
            self.byte_pos
        } else {
            *self
                .byte_to_char
                .get(self.byte_pos)
                .unwrap_or(&self.chars.len())
        }
    }

    fn advance_chars(&mut self, count: usize) {
        if self.ascii {
            self.byte_pos = (self.byte_pos + count).min(self.bytes.len());
        } else {
            let char_start = self.char_index();
            let char_end = (char_start + count).min(self.chars.len());
            self.byte_pos = self.char_to_byte[char_end];
        }
    }

    /// The byte range of the next word, without allocating. The range is a
    /// slice of the line the tokenizer was built from.
    pub fn next_term_range(&mut self) -> Option<Range<usize>> {
        if self.skip_nonwords_and_flags() {
            return None;
        }
        let char_start = self.char_index();
        let count = if self.ascii {
            scan_bytes(self.bytes, self.byte_pos)
        } else {
            scan_chars(&self.chars, char_start)
        };
        if count == 0 {
            if !self.eos() {
                self.advance_chars(1);
            }
            return None;
        }
        let byte_start = self.byte_pos;
        let byte_end = if self.ascii {
            byte_start + count
        } else {
            self.char_to_byte[char_start + count]
        };
        self.advance_chars(count);
        if count < self.config.word_minimum_length {
            return None;
        }
        Some(byte_start..byte_end)
    }

    pub fn known_in(&self, term: &str, wordlists: &[Arc<Wordlist>]) -> bool {
        let normalized = spellr_normalize_cow(term);
        wordlists
            .iter()
            .any(|wordlist| wordlist.includes_normalized(&normalized))
    }

    fn current_byte(&self) -> u8 {
        if self.eos() {
            0
        } else {
            self.bytes[self.byte_pos]
        }
    }

    fn skip_nonwords_and_flags(&mut self) -> bool {
        if self.skip_nonwords() {
            return true;
        }
        if self.skip_and_track_enable() {
            return true;
        }
        self.skip_and_track_disable()
    }

    fn skip_nonwords(&mut self) -> bool {
        let first = self.current_byte();
        if self.skip_not_even() {
            return true;
        }
        if first == b'\\' {
            if self.skip_shell_color_escape() {
                return true;
            }
            if self.skip_backslash_escape() {
                return true;
            }
        }
        if first == b'%' && self.skip_url_encoded() {
            return true;
        }
        if (first == b'#' || first == b'0') && self.skip_hex() {
            return true;
        }
        if self.url_possible() && self.skip_url() {
            return true;
        }
        if self.skip_key_pattern() {
            return true;
        }
        if self.skip_key_heuristically() {
            return true;
        }
        self.skip_after_key()
    }

    fn skip_not_even(&mut self) -> bool {
        if self.ascii {
            let start = self.byte_pos;
            let mut index = start;
            while index < self.bytes.len() && !not_even_excluded_byte(self.bytes[index]) {
                index += 1;
            }
            if index == start {
                return false;
            }
            self.byte_pos = index;
            return true;
        }
        let start = self.char_index();
        let mut index = start;
        while index < self.chars.len() && !not_even_excluded(self.chars[index]) {
            index += 1;
        }
        if index == start {
            return false;
        }
        self.advance_chars(index - start);
        true
    }

    fn url_possible(&self) -> bool {
        let offset = self.byte_pos;
        if offset >= self.bytes.len() {
            return false;
        }
        let stop = (offset + URL_LOOKAHEAD).min(self.bytes.len());
        let mut index = offset;
        let mut saw_slash = false;
        let mut saw_at = false;
        while index < stop {
            let byte = self.bytes[index];
            if byte == b' ' || byte == b'\t' || byte == b'\n' || byte == b'\r' {
                break;
            }
            if byte == b'/' {
                saw_slash = true;
            }
            if byte == b'@' {
                saw_at = true;
            }
            index += 1;
        }
        saw_slash || saw_at || self.starts_with_mailto(offset)
    }

    fn skip_url_encoded(&mut self) -> bool {
        let offset = self.byte_pos;
        if offset + 3 > self.bytes.len() {
            return false;
        }
        if self.bytes[offset] != b'%' {
            return false;
        }
        if !url_encoded_byte(self.bytes[offset + 1]) || !url_encoded_byte(self.bytes[offset + 2]) {
            return false;
        }
        self.byte_pos = offset + 3;
        true
    }

    fn skip_hex(&mut self) -> bool {
        let offset = self.byte_pos;
        let limit = self.bytes.len();
        let first = self.bytes[offset];
        if first == b'#' {
            if offset + 7 <= limit
                && hex_run(self.bytes, offset + 1, 6)
                && !self.next_is_letter(offset + 7)
            {
                self.byte_pos = offset + 7;
                return true;
            }
            if offset + 4 <= limit
                && hex_run(self.bytes, offset + 1, 3)
                && !self.next_is_letter(offset + 4)
            {
                self.byte_pos = offset + 4;
                return true;
            }
            return false;
        }
        if offset + 2 > limit {
            return false;
        }
        let second = self.bytes[offset + 1];
        if second != b'x' && second != b'X' {
            return false;
        }
        let mut index = offset + 2;
        let start = index;
        while index < limit && self.bytes[index].is_ascii_hexdigit() {
            index += 1;
        }
        if index == start || self.next_is_letter(index) {
            return false;
        }
        self.byte_pos = index;
        true
    }

    fn skip_literal(&mut self, text: &str) -> bool {
        let offset = self.byte_pos;
        let bytes = text.as_bytes();
        if offset + bytes.len() > self.bytes.len()
            || &self.bytes[offset..offset + bytes.len()] != bytes
        {
            return false;
        }
        self.byte_pos = offset + bytes.len();
        true
    }

    fn starts_with_mailto(&self, offset: usize) -> bool {
        self.bytes.len() >= offset + 7 && &self.bytes[offset..offset + 7] == b"mailto:"
    }

    fn skip_shell_color_escape(&mut self) -> bool {
        let offset = self.byte_pos;
        let limit = self.bytes.len();
        let mut index = offset + 1;
        if index >= limit {
            return false;
        }
        let byte = self.bytes[index];
        if byte == b'e' {
            index += 1;
        } else if byte == b'0' {
            if index + 2 >= limit || self.bytes[index + 1] != b'3' || self.bytes[index + 2] != b'3'
            {
                return false;
            }
            index += 3;
        } else if byte == b'3' {
            if index + 1 >= limit || self.bytes[index + 1] != b'3' {
                return false;
            }
            index += 2;
        } else {
            return false;
        }
        if index >= limit || self.bytes[index] != b'[' {
            return false;
        }
        index += 1;
        let start = index;
        while index < limit && self.bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return false;
        }
        while index < limit && self.bytes[index] == b';' {
            let part = index + 1;
            let mut cursor = part;
            while cursor < limit && self.bytes[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor == part {
                break;
            }
            index = cursor;
        }
        if index >= limit || self.bytes[index] != b'm' {
            return false;
        }
        self.byte_pos = index + 1;
        true
    }

    fn skip_backslash_escape(&mut self) -> bool {
        let offset = self.byte_pos;
        if offset + 2 > self.bytes.len() || !letter_byte(self.bytes[offset + 1]) {
            return false;
        }
        self.byte_pos = offset + 2;
        true
    }

    fn skip_key_pattern(&mut self) -> bool {
        let offset = self.byte_pos;
        let limit = self.bytes.len();
        if offset >= limit {
            return false;
        }
        let Some(finish) = self.key_pattern_end(offset, limit) else {
            return false;
        };
        if self.next_is_alnum(finish) {
            return false;
        }
        self.byte_pos = finish;
        true
    }

    fn key_pattern_end(&self, offset: usize, limit: usize) -> Option<usize> {
        let first = self.bytes[offset];
        match first {
            b'S' => {
                if !self.literal_at(offset, "SG.") {
                    return None;
                }
                let mut index = offset + 3;
                if !run_of(self.bytes, index, 22, limit, 0) {
                    return None;
                }
                index += 22;
                if index >= limit || self.bytes[index] != b'.' {
                    return None;
                }
                index += 1;
                if !run_of(self.bytes, index, 43, limit, 0) {
                    return None;
                }
                Some(index + 43)
            }
            b'p' => {
                if !self.literal_at(offset, "prg-") {
                    return None;
                }
                let mut index = offset + 4;
                if !run_of(self.bytes, index, 8, limit, 1) {
                    return None;
                }
                index += 8;
                for count in [4, 4, 4, 12] {
                    if index >= limit || self.bytes[index] != b'-' {
                        return None;
                    }
                    index += 1;
                    if !run_of(self.bytes, index, count, limit, 1) {
                        return None;
                    }
                    index += count;
                }
                Some(index)
            }
            b'G' => {
                if !self.literal_at(offset, "GTM-") {
                    return None;
                }
                let index = offset + 4;
                if !run_of(self.bytes, index, 7, limit, 2) {
                    return None;
                }
                Some(index + 7)
            }
            b's' => {
                if self.literal_at(offset, "sha512-") {
                    let index = offset + 7;
                    if !run_of(self.bytes, index, 88, limit, 4) {
                        return None;
                    }
                    Some(index + 88)
                } else if self.literal_at(offset, "sha1-") {
                    let index = offset + 5;
                    if !run_of(self.bytes, index, 28, limit, 3) {
                        return None;
                    }
                    Some(index + 28)
                } else {
                    None
                }
            }
            b'd' => self.data_url_end(offset, limit),
            _ => None,
        }
    }

    fn data_url_end(&self, offset: usize, limit: usize) -> Option<usize> {
        if !self.literal_at(offset, "data:") {
            return None;
        }
        let index = offset + 5;
        let mut comma = index;
        while comma < limit && data_media_byte(self.bytes[comma]) {
            comma += 1;
        }
        if comma >= limit || self.bytes[comma] != b',' {
            return None;
        }
        if comma - index < 7 || !self.literal_at(comma - 7, ";base64") {
            return None;
        }
        let mut cursor = comma + 1;
        let start = cursor;
        while cursor < limit && data_payload_byte(self.bytes[cursor]) {
            cursor += 1;
        }
        if cursor == start {
            return None;
        }
        while cursor < limit && self.bytes[cursor] == b'=' {
            cursor += 1;
        }
        Some(cursor)
    }

    fn literal_at(&self, offset: usize, text: &str) -> bool {
        let bytes = text.as_bytes();
        self.bytes.len() >= offset + bytes.len()
            && &self.bytes[offset..offset + bytes.len()] == bytes
    }

    fn skip_url(&mut self) -> bool {
        let offset = self.byte_pos;
        let limit = self.bytes.len();
        let finish = self
            .url_scheme_alternative(offset, limit)
            .or_else(|| self.url_userinfo_alternative(offset, limit))
            .or_else(|| self.url_hostname_alternative(offset, limit));
        let Some(finish) = finish else {
            return false;
        };
        self.byte_pos = finish;
        true
    }

    fn url_scheme_alternative(&self, offset: usize, limit: usize) -> Option<usize> {
        let index = self.match_url_scheme(offset, limit)?;
        let index = self.match_userinfo(index, limit);
        let index = self.match_hostname(index, limit)?;
        let index = self.match_port(index, limit);
        let index = self.match_path(index, limit);
        Some(self.match_rest(index, limit))
    }

    fn url_userinfo_alternative(&self, offset: usize, limit: usize) -> Option<usize> {
        let index = self.match_userinfo(offset, limit);
        if index == offset {
            return None;
        }
        let index = self.match_hostname(index, limit)?;
        let index = self.match_port(index, limit);
        let index = self.match_path(index, limit);
        Some(self.match_rest(index, limit))
    }

    fn url_hostname_alternative(&self, offset: usize, limit: usize) -> Option<usize> {
        let index = self.match_hostname(offset, limit)?;
        let index = self.match_port(index, limit);
        let after_port = index;
        let index = self.match_path(index, limit);
        if index == after_port {
            return None;
        }
        Some(self.match_rest(index, limit))
    }

    fn match_url_scheme(&self, offset: usize, limit: usize) -> Option<usize> {
        if offset + 2 <= limit && self.bytes[offset] == b'/' && self.bytes[offset + 1] == b'/' {
            return Some(offset + 2);
        }
        for (text, size) in [
            ("http://", 7usize),
            ("https://", 8),
            ("sftp://", 7),
            ("ftp://", 6),
            ("mailto:", 7),
        ] {
            if self.literal_at(offset, text) {
                return Some(offset + size);
            }
        }
        None
    }

    fn match_userinfo(&self, offset: usize, limit: usize) -> usize {
        let mut index = offset;
        while index < limit && url_alnum_byte(self.bytes[index]) {
            index += 1;
        }
        if index == offset {
            return offset;
        }
        if index + 1 < limit && self.bytes[index] == b':' {
            let mut cursor = index + 1;
            let start = cursor;
            while cursor < limit && url_alnum_byte(self.bytes[cursor]) {
                cursor += 1;
            }
            if cursor > start && cursor < limit && self.bytes[cursor] == b'@' {
                return cursor + 1;
            }
        }
        if index < limit && self.bytes[index] == b'@' {
            return index + 1;
        }
        offset
    }

    fn match_hostname(&self, offset: usize, limit: usize) -> Option<usize> {
        let index = self.match_host_label(offset, limit);
        if index > offset {
            let mut index = index;
            let mut dots = 0;
            while index < limit && self.bytes[index] == b'.' {
                let label_end = self.match_host_label(index + 1, limit);
                if label_end == index + 1 {
                    break;
                }
                index = label_end;
                dots += 1;
            }
            if dots > 0 {
                return Some(index);
            }
        }
        if self.literal_at(offset, "localhost") {
            return Some(offset + 9);
        }
        None
    }

    fn match_host_label(&self, offset: usize, limit: usize) -> usize {
        let mut index = offset;
        while index < limit && host_label_byte(self.bytes[index]) {
            index += 1;
        }
        index
    }

    fn match_port(&self, offset: usize, limit: usize) -> usize {
        if !(offset < limit && self.bytes[offset] == b':') {
            return offset;
        }
        let start = offset + 1;
        let mut index = start;
        while index < limit && self.bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            offset
        } else {
            index
        }
    }

    fn match_path(&self, offset: usize, limit: usize) -> usize {
        if !(offset < limit && self.bytes[offset] == b'/') {
            return offset;
        }
        let mut index = offset + 1;
        while index < limit {
            let byte = self.bytes[index];
            if path_byte(byte) {
                index += 1;
            } else if byte == b'%' && percent_escape(self.bytes, index, limit) {
                index += 3;
            } else {
                break;
            }
        }
        index
    }

    fn match_query(&self, offset: usize, limit: usize) -> usize {
        if !(offset < limit && self.bytes[offset] == b'?') {
            return offset;
        }
        let mut index = self.match_query_part(offset + 1, limit);
        if index == offset + 1 {
            return offset;
        }
        while index < limit && self.bytes[index] == b'&' {
            let part_end = self.match_query_part(index + 1, limit);
            if part_end == index + 1 {
                break;
            }
            index = part_end;
        }
        index
    }

    fn match_query_part(&self, offset: usize, limit: usize) -> usize {
        let mut index = offset;
        while index < limit {
            let byte = self.bytes[index];
            if query_byte(byte) {
                index += 1;
            } else if byte == b'%' && percent_escape(self.bytes, index, limit) {
                index += 3;
            } else {
                break;
            }
        }
        index
    }

    fn match_fragment(&self, offset: usize, limit: usize) -> usize {
        if !(offset < limit && self.bytes[offset] == b'#') {
            return offset;
        }
        let mut index = offset + 1;
        let start = index;
        while index < limit {
            let byte = self.bytes[index];
            if fragment_byte(byte) {
                index += 1;
            } else if byte == b'%' && percent_escape(self.bytes, index, limit) {
                index += 3;
            } else {
                break;
            }
        }
        if index == start {
            offset
        } else {
            index
        }
    }

    fn match_rest(&self, offset: usize, limit: usize) -> usize {
        let index = self.match_query(offset, limit);
        self.match_fragment(index, limit)
    }

    fn next_is_letter(&self, index: usize) -> bool {
        match self.bytes.get(index) {
            None => false,
            Some(byte) => {
                if *byte < 128 {
                    letter_byte(*byte)
                } else {
                    true
                }
            }
        }
    }

    fn next_is_alnum(&self, index: usize) -> bool {
        match self.bytes.get(index) {
            None => false,
            Some(byte) => {
                if *byte < 128 {
                    letter_byte(*byte) || byte.is_ascii_digit()
                } else {
                    true
                }
            }
        }
    }

    fn skip_key_heuristically(&mut self) -> bool {
        if !self.skip_key {
            return false;
        }
        let offset = self.byte_pos;
        let limit = self.bytes.len();
        if offset >= limit {
            return false;
        }
        let first = self.bytes[offset];
        if !letter_byte(first) && !first.is_ascii_digit() {
            return false;
        }
        let mut finish = offset;
        while finish < limit && key_char(self.bytes[finish]) {
            finish += 1;
        }
        while finish < limit && self.bytes[finish] == b'=' {
            finish += 1;
        }
        let length = finish - offset;
        if length < self.config.key_minimum_length {
            return false;
        }
        if !three_chunk(self.bytes, offset, finish) || self.next_is_alnum(finish) {
            return false;
        }
        if length > KEY_MAX_LENGTH {
            self.byte_pos = finish;
            return true;
        }
        let possible = &self.line[offset..finish];
        if !min_alpha(possible, self.config.word_minimum_length) {
            return false;
        }
        if !self.bayes.key(possible) {
            return false;
        }
        self.byte_pos = finish;
        true
    }

    fn skip_after_key(&mut self) -> bool {
        if self.skip_leftover() || self.skip_repeated_letters() {
            return true;
        }
        self.skip_sequential_letters()
    }

    fn skip_leftover(&mut self) -> bool {
        if self.ascii {
            if self.byte_pos >= self.bytes.len() {
                return false;
            }
            let first = self.bytes[self.byte_pos];
            if first == b'/' || first == b'%' || first == b'#' || first == b'\\' {
                self.byte_pos += 1;
                return true;
            }
            if !first.is_ascii_digit() {
                return false;
            }
            let mut count = 0;
            while self.byte_pos + count < self.bytes.len()
                && self.bytes[self.byte_pos + count].is_ascii_digit()
            {
                count += 1;
            }
            self.advance_chars(count);
            return true;
        }
        let start = self.char_index();
        if start >= self.chars.len() {
            return false;
        }
        let first = self.chars[start];
        if first == '/' || first == '%' || first == '#' || first == '\\' {
            self.advance_chars(1);
            return true;
        }
        if !first.is_ascii_digit() {
            return false;
        }
        let mut count = 0;
        while start + count < self.chars.len() && self.chars[start + count].is_ascii_digit() {
            count += 1;
        }
        self.advance_chars(count);
        true
    }

    fn skip_repeated_letters(&mut self) -> bool {
        if self.ascii {
            if self.byte_pos + 1 >= self.bytes.len() {
                return false;
            }
            let first = self.bytes[self.byte_pos];
            if !letter_byte(first) {
                return false;
            }
            let mut count = 1;
            while self.byte_pos + count < self.bytes.len()
                && self.bytes[self.byte_pos + count] == first
            {
                count += 1;
            }
            if count < 2 {
                return false;
            }
            if self.byte_pos + count < self.bytes.len()
                && letter_byte(self.bytes[self.byte_pos + count])
            {
                return false;
            }
            self.advance_chars(count);
            return true;
        }
        let start = self.char_index();
        if start + 1 >= self.chars.len() {
            return false;
        }
        let first = self.chars[start];
        if !letter(first) {
            return false;
        }
        let mut count = 1;
        while start + count < self.chars.len() && self.chars[start + count] == first {
            count += 1;
        }
        if count < 2 {
            return false;
        }
        if start + count < self.chars.len() && letter(self.chars[start + count]) {
            return false;
        }
        self.advance_chars(count);
        true
    }

    fn skip_sequential_letters(&mut self) -> bool {
        if self.ascii {
            if self.byte_pos >= self.bytes.len() {
                return false;
            }
            let mut expected = b'a';
            let mut count = 0;
            while self.byte_pos + count < self.bytes.len() {
                let byte = self.bytes[self.byte_pos + count];
                let down = if byte.is_ascii_uppercase() {
                    byte + 32
                } else {
                    byte
                };
                if down != expected {
                    break;
                }
                count += 1;
                if expected == b'z' {
                    break;
                }
                expected += 1;
            }
            if count < 3 {
                return false;
            }
            if self.byte_pos + count < self.bytes.len()
                && letter_byte(self.bytes[self.byte_pos + count])
            {
                return false;
            }
            self.advance_chars(count);
            return true;
        }
        let start = self.char_index();
        if start >= self.chars.len() {
            return false;
        }
        let mut expected = 'a';
        let mut count = 0;
        while start + count < self.chars.len()
            && self.chars[start + count]
                .to_lowercase()
                .next()
                .unwrap_or(self.chars[start + count])
                == expected
        {
            count += 1;
            if expected == 'z' {
                break;
            }
            expected = char::from_u32(expected as u32 + 1).unwrap_or('z');
        }
        if count < 3 {
            return false;
        }
        if start + count < self.chars.len() && letter(self.chars[start + count]) {
            return false;
        }
        self.advance_chars(count);
        true
    }

    fn skip_and_track_disable(&mut self) -> bool {
        if self.disabled.get() || self.current_byte() != b's' {
            return false;
        }
        if !self.skip_literal("spellr:disable") {
            return false;
        }
        self.disabled.set(true);
        true
    }

    fn skip_and_track_enable(&mut self) -> bool {
        if !self.disabled.get() || self.current_byte() != b's' {
            return false;
        }
        if !self.skip_literal("spellr:enable") {
            return false;
        }
        self.disabled.set(false);
        true
    }
}

fn letter_byte(byte: u8) -> bool {
    byte.is_ascii_alphabetic()
}

fn letter(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphabetic()
    } else {
        c.is_alphabetic()
    }
}

fn not_even_excluded_byte(byte: u8) -> bool {
    byte.is_ascii_alphabetic()
        || byte.is_ascii_digit()
        || byte == b'/'
        || byte == b'%'
        || byte == b'#'
        || byte == b'\\'
}

fn not_even_excluded(c: char) -> bool {
    if c.is_ascii() {
        not_even_excluded_byte(c as u8)
    } else {
        c.is_alphabetic()
    }
}

fn url_encoded_byte(byte: u8) -> bool {
    (b'0'..=b'8').contains(&byte) || (b'A'..=b'F').contains(&byte)
}

fn hex_run(bytes: &[u8], start: usize, count: usize) -> bool {
    bytes.len() >= start + count
        && bytes[start..start + count]
            .iter()
            .all(u8::is_ascii_hexdigit)
}

fn run_of(bytes: &[u8], start: usize, count: usize, limit: usize, kind: u8) -> bool {
    if start + count > limit {
        return false;
    }
    (0..count).all(|index| key_class_byte(bytes[start + index], kind))
}

fn key_class_byte(byte: u8, kind: u8) -> bool {
    match kind {
        0 => letter_byte(byte) || byte.is_ascii_digit() || byte == b'_' || byte == b'-',
        1 => byte.is_ascii_hexdigit(),
        2 => byte.is_ascii_uppercase() || byte.is_ascii_digit(),
        3 => {
            letter_byte(byte)
                || byte.is_ascii_digit()
                || byte == b'='
                || byte == b'+'
                || byte == b'/'
        }
        _ => {
            letter_byte(byte)
                || byte.is_ascii_digit()
                || byte == b'='
                || byte == b';'
                || byte == b'+'
                || byte == b'/'
        }
    }
}

fn data_media_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase()
        || byte.is_ascii_digit()
        || byte == b'/'
        || byte == b';'
        || byte == b'-'
}

fn data_payload_byte(byte: u8) -> bool {
    letter_byte(byte) || byte.is_ascii_digit() || byte == b'+' || byte == b'/'
}

fn url_alnum_byte(byte: u8) -> bool {
    letter_byte(byte) || byte.is_ascii_digit() || byte >= 128
}

fn host_label_byte(byte: u8) -> bool {
    url_alnum_byte(byte) || byte == b'-' || byte == b'\\'
}

fn path_byte(byte: u8) -> bool {
    url_alnum_byte(byte)
        || byte == b'='
        || byte == b'@'
        || byte == b'!'
        || byte == b'$'
        || byte == b'&'
        || byte == b'~'
        || byte == b'-'
        || byte == b'/'
        || byte == b'.'
        || byte == b'_'
        || byte == b'\\'
}

fn query_byte(byte: u8) -> bool {
    url_alnum_byte(byte)
        || byte == b'='
        || byte == b'!'
        || byte == b'$'
        || byte == b'-'
        || byte == b'/'
        || byte == b'.'
        || byte == b'_'
        || byte == b'\\'
}

fn fragment_byte(byte: u8) -> bool {
    url_alnum_byte(byte)
        || byte == b'='
        || byte == b'!'
        || byte == b'$'
        || byte == b'&'
        || byte == b'-'
        || byte == b'/'
        || byte == b'.'
        || byte == b'\\'
}

fn percent_escape(bytes: &[u8], offset: usize, limit: usize) -> bool {
    offset + 2 < limit
        && bytes[offset + 1].is_ascii_hexdigit()
        && bytes[offset + 2].is_ascii_hexdigit()
}

fn key_char(byte: u8) -> bool {
    letter_byte(byte)
        || byte.is_ascii_digit()
        || byte == b'-'
        || byte == b'_'
        || byte == b'/'
        || byte == b'+'
}

fn three_chunk(bytes: &[u8], offset: usize, stop: usize) -> bool {
    let first = bytes[offset];
    if letter_byte(first) {
        let mut seen_digit = false;
        for byte in &bytes[offset..stop] {
            if byte.is_ascii_digit() {
                seen_digit = true;
            } else if seen_digit && letter_byte(*byte) {
                return true;
            }
        }
        false
    } else if first.is_ascii_digit() {
        let mut seen_letter = false;
        for byte in &bytes[offset..stop] {
            if letter_byte(*byte) {
                seen_letter = true;
            } else if seen_letter && byte.is_ascii_digit() {
                return true;
            }
        }
        false
    } else {
        false
    }
}

fn min_alpha(text: &str, minimum: usize) -> bool {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < minimum {
        return false;
    }
    for start in 0..=chars.len() - minimum {
        let window = &chars[start..start + minimum];
        if window.iter().all(|c| c.is_ascii_lowercase())
            || window.iter().all(|c| c.is_ascii_uppercase())
            || (window[0].is_ascii_uppercase()
                && window[1..].iter().all(|c| c.is_ascii_lowercase()))
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::key_tuner::NaiveBayes;
    use crate::paths::Library;
    use std::cell::Cell;
    use std::path::PathBuf;

    fn terms(line: &str) -> Vec<String> {
        let config = Config::new(PathBuf::from("/tmp/spellr-rs-tokenizer-test"), None);
        let bayes = NaiveBayes::load(&Library::from_env(), config.key_heuristic_weight);
        let disabled = Cell::new(false);
        let mut tokenizer = LineTokenizer::new(line, &config, &bayes, true, &disabled);
        let mut result = Vec::new();
        while !tokenizer.eos() {
            if let Some(range) = tokenizer.next_term_range() {
                if !tokenizer.disabled() {
                    result.push(line[range].to_string());
                }
            }
        }
        result
    }

    #[test]
    fn word_shapes_match_the_original() {
        assert_eq!(
            terms("HTTParty DVD's caf\u{e9} na\u{ef}ve"),
            vec!["HTT", "Party", "DVD", "caf\u{e9}", "na\u{ef}ve"]
        );
    }

    #[test]
    fn skips_urls_keys_hex_and_sequences() {
        assert!(terms("https://example.com/path?q=1").is_empty());
        assert!(terms("#deadbe").is_empty());
        assert!(terms("e2mmap").is_empty());
        assert!(terms("abc123def456").is_empty());
        assert!(terms("abcdef").is_empty());
        assert!(terms("aaaa").is_empty());
    }

    #[test]
    fn disable_and_enable_span_lines() {
        let config = Config::new(PathBuf::from("/tmp/spellr-rs-tokenizer-test"), None);
        let bayes = NaiveBayes::load(&Library::from_env(), config.key_heuristic_weight);
        let disabled = Cell::new(false);
        assert!(terms_context("spellr:disable", &config, &bayes, &disabled).is_empty());
        assert!(disabled.get());
        assert!(terms_context("teh mispelled", &config, &bayes, &disabled).is_empty());
        assert!(terms_context("spellr:enable", &config, &bayes, &disabled).is_empty());
        assert!(!disabled.get());
        assert_eq!(
            terms_context("teh mispelled", &config, &bayes, &disabled),
            vec!["teh", "mispelled"]
        );
    }

    fn terms_context(
        line: &str,
        config: &Config,
        bayes: &NaiveBayes,
        disabled: &Cell<bool>,
    ) -> Vec<String> {
        let mut tokenizer = LineTokenizer::new(line, config, bayes, true, disabled);
        let mut result = Vec::new();
        while !tokenizer.eos() {
            if let Some(range) = tokenizer.next_term_range() {
                if !tokenizer.disabled() {
                    result.push(line[range].to_string());
                }
            }
        }
        result
    }
}
