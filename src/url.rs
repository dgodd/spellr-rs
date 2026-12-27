// Recognise a url, an email address or a bare hostname with a path, so the
// tokenizer can skip it as a whole. Every matcher takes a byte offset and
// returns where the match ends.

const URL_LOOKAHEAD: usize = 1024;

/// Finds urls in one line. The tokenizer asks at nearly every offset, and
/// a url is only possible where a `/` or `@` follows before the next
/// whitespace, so that answer is kept per whitespace-delimited segment.
pub struct UrlFinder<'a> {
    url: Url<'a>,
    /// The segment last scanned: `[start, end)`, and its last `/` or `@`.
    segment: Option<Segment>,
}

#[derive(Clone, Copy)]
struct Segment {
    start: usize,
    end: usize,
    last_mark: Option<usize>,
}

impl<'a> UrlFinder<'a> {
    pub fn new(bytes: &'a [u8]) -> UrlFinder<'a> {
        UrlFinder {
            url: Url { bytes },
            segment: None,
        }
    }

    /// The end of a url starting at `offset`, if one does.
    pub fn end_at(&mut self, offset: usize) -> Option<usize> {
        if !self.possible(offset) {
            return None;
        }
        self.url.end_at(offset)
    }

    /// The same answer as `Url::possible`, from the cached segment.
    fn possible(&mut self, offset: usize) -> bool {
        let bytes = self.url.bytes;
        if offset >= bytes.len() {
            return false;
        }
        let segment = match self.segment {
            Some(segment) if segment.start <= offset && offset < segment.end => segment,
            _ => {
                let segment = scan_segment(bytes, offset);
                self.segment = Some(segment);
                segment
            }
        };
        if segment.end - offset > URL_LOOKAHEAD {
            return self.url.possible(offset);
        }
        segment.last_mark.is_some_and(|mark| mark >= offset)
            || self.url.literal_at(offset, "mailto:")
    }
}

/// The run of non-whitespace from `start`, and its last `/` or `@`.
fn scan_segment(bytes: &[u8], start: usize) -> Segment {
    let mut last_mark = None;
    let mut end = start;
    while end < bytes.len() && !url_space(bytes[end]) {
        if bytes[end] == b'/' || bytes[end] == b'@' {
            last_mark = Some(end);
        }
        end += 1;
    }
    Segment {
        start,
        end,
        last_mark,
    }
}

fn url_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

pub struct Url<'a> {
    bytes: &'a [u8],
}

impl<'a> Url<'a> {
    #[cfg(test)]
    pub fn new(bytes: &'a [u8]) -> Url<'a> {
        Url { bytes }
    }

    /// The end of a url starting at `offset`, if one does, without the
    /// cheap `possible` pre-check.
    fn end_at(&self, offset: usize) -> Option<usize> {
        let limit = self.bytes.len();
        self.url_scheme_alternative(offset, limit)
            .or_else(|| self.url_userinfo_alternative(offset, limit))
            .or_else(|| self.url_hostname_alternative(offset, limit))
    }

    /// Whether a `/` or `@` follows `offset` before whitespace, within the
    /// lookahead, or the text starts with `mailto:`.
    fn possible(&self, offset: usize) -> bool {
        if offset >= self.bytes.len() {
            return false;
        }
        let stop = (offset + URL_LOOKAHEAD).min(self.bytes.len());
        let mut index = offset;
        let mut saw_slash = false;
        let mut saw_at = false;
        while index < stop {
            let byte = self.bytes[index];
            if url_space(byte) {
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
        saw_slash || saw_at || self.literal_at(offset, "mailto:")
    }

    fn literal_at(&self, offset: usize, text: &str) -> bool {
        literal_at(self.bytes, offset, text)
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
}

pub fn literal_at(bytes: &[u8], offset: usize, text: &str) -> bool {
    bytes
        .get(offset..)
        .is_some_and(|rest| rest.starts_with(text.as_bytes()))
}

fn url_alnum_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte >= 128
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The cached pre-check must agree with the direct scan at every offset,
    /// whichever order the offsets are asked in.
    #[test]
    fn the_segment_cache_agrees_with_scanning() {
        let long = format!("x{}/y z", "a".repeat(URL_LOOKAHEAD + 10));
        let lines = [
            "see https://example.com/path?q=1#top and me@example.com, or mailto:me",
            "a/b c@d\tend/ \r\n//x",
            "no marks in this line at all",
            "trailing/",
            "",
            long.as_str(),
        ];
        for line in lines {
            let bytes = line.as_bytes();
            let direct = Url::new(bytes);
            let mut forward = UrlFinder::new(bytes);
            for offset in 0..=bytes.len() {
                assert_eq!(
                    forward.possible(offset),
                    offset < bytes.len() && direct.possible(offset),
                    "{line:?} {offset}"
                );
            }
            let mut backward = UrlFinder::new(bytes);
            for offset in (0..=bytes.len()).rev() {
                assert_eq!(
                    backward.possible(offset),
                    offset < bytes.len() && direct.possible(offset),
                    "{line:?} {offset}"
                );
            }
        }
    }
}
