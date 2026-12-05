// A small YAML reader for the shapes spellr's config and classifier data use:
// indentation-based maps and sequences, flow `{}`/`[]`, quoted and plain
// scalars, and comments.

#[derive(Clone, Debug, PartialEq)]
pub enum Yaml {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Seq(Vec<Yaml>),
    Map(Vec<(String, Yaml)>),
}

impl Yaml {
    pub fn get(&self, key: &str) -> Option<&Yaml> {
        match self {
            Yaml::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Yaml::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Yaml::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Yaml::Int(i) => Some(*i as f64),
            Yaml::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Yaml::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn string_list(&self) -> Vec<String> {
        match self {
            Yaml::Seq(items) => items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect(),
            Yaml::Str(s) => vec![s.clone()],
            _ => Vec::new(),
        }
    }
}

pub fn parse(text: &str) -> Yaml {
    let lines = preprocess(text);
    if lines.is_empty() {
        return Yaml::Null;
    }
    let mut index = 0;
    let indent = lines[0].indent;
    parse_block(&lines, &mut index, indent)
}

#[derive(Clone, Debug)]
struct Line {
    indent: usize,
    text: String,
}

fn preprocess(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let without_comment = strip_comment(raw);
        let trimmed = without_comment.trim_end();
        if trimmed.trim().is_empty() {
            continue;
        }
        if trimmed.trim_start() == "---" || trimmed.trim_start() == "..." {
            continue;
        }
        let indent = trimmed.len() - trimmed.trim_start().len();
        lines.push(Line {
            indent,
            text: trimmed.trim_start().to_string(),
        });
    }
    lines
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(q) = quote {
            if q == b'"' && byte == b'\\' && !escaped {
                escaped = true;
                index += 1;
                continue;
            }
            if byte == q && !escaped {
                quote = None;
            }
            escaped = false;
        } else if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        } else if byte == b'#'
            && (index == 0 || bytes[index - 1] == b' ' || bytes[index - 1] == b'\t')
        {
            return &line[..index];
        }
        index += 1;
    }
    line
}

fn is_seq_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

fn parse_block(lines: &[Line], index: &mut usize, indent: usize) -> Yaml {
    if *index >= lines.len() {
        return Yaml::Null;
    }
    if lines[*index].indent == indent && is_seq_item(&lines[*index].text) {
        return parse_seq(lines, index, indent);
    }
    parse_map(lines, index, indent)
}

fn parse_seq(lines: &[Line], index: &mut usize, indent: usize) -> Yaml {
    let mut items = Vec::new();
    while *index < lines.len() && lines[*index].indent == indent && is_seq_item(&lines[*index].text)
    {
        let content = lines[*index].text[1..].trim().to_string();
        *index += 1;
        if content.is_empty() {
            if *index < lines.len() && lines[*index].indent > indent {
                let child_indent = lines[*index].indent;
                items.push(parse_block(lines, index, child_indent));
            } else {
                items.push(Yaml::Null);
            }
        } else if let Some((key, value_text)) = split_map_entry(&content) {
            let mut entries = Vec::new();
            let value = if value_text.is_empty() {
                if *index < lines.len() && lines[*index].indent > indent {
                    let child_indent = lines[*index].indent;
                    parse_block(lines, index, child_indent)
                } else {
                    Yaml::Null
                }
            } else {
                parse_scalar(&value_text)
            };
            entries.push((key, value));
            if *index < lines.len() && lines[*index].indent > indent {
                let child_indent = lines[*index].indent;
                if let Yaml::Map(rest) = parse_block(lines, index, child_indent) {
                    entries.extend(rest);
                }
            }
            items.push(Yaml::Map(entries));
        } else {
            items.push(parse_scalar(&content));
        }
    }
    Yaml::Seq(items)
}

fn parse_map(lines: &[Line], index: &mut usize, indent: usize) -> Yaml {
    let mut entries: Vec<(String, Yaml)> = Vec::new();
    while *index < lines.len() && lines[*index].indent == indent {
        let text = lines[*index].text.clone();
        if is_seq_item(&text) {
            break;
        }
        let Some((key, value_text)) = split_map_entry(&text) else {
            *index += 1;
            continue;
        };
        *index += 1;
        let value = if value_text.is_empty() {
            if *index < lines.len() && lines[*index].indent > indent {
                let child_indent = lines[*index].indent;
                parse_block(lines, index, child_indent)
            } else if *index < lines.len()
                && lines[*index].indent == indent
                && is_seq_item(&lines[*index].text)
            {
                // YAML allows a sequence at the same indentation as its key.
                parse_seq(lines, index, indent)
            } else {
                Yaml::Null
            }
        } else {
            parse_scalar(&value_text)
        };
        if let Some(existing) = entries.iter_mut().find(|(k, _)| *k == key) {
            existing.1 = value;
        } else {
            entries.push((key, value));
        }
    }
    Yaml::Map(entries)
}

fn split_map_entry(text: &str) -> Option<(String, String)> {
    let bytes = text.as_bytes();
    let mut quote: Option<u8> = None;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        } else if byte == b':' {
            let next = bytes.get(index + 1).copied();
            if next.is_none() || next == Some(b' ') || next == Some(b'\t') {
                let key = text[..index].trim();
                let value = text[index + 1..].trim();
                if key.is_empty() {
                    return None;
                }
                return Some((unquote(key), value.to_string()));
            }
        }
        index += 1;
    }
    None
}

fn parse_scalar(text: &str) -> Yaml {
    let text = text.trim();
    if text.is_empty() {
        return Yaml::Null;
    }
    if text == "{}" {
        return Yaml::Map(Vec::new());
    }
    if text == "[]" {
        return Yaml::Seq(Vec::new());
    }
    if text.starts_with('{') && text.ends_with('}') {
        return parse_flow_map(&text[1..text.len() - 1]);
    }
    if text.starts_with('[') && text.ends_with(']') {
        return parse_flow_seq(&text[1..text.len() - 1]);
    }
    if (text.starts_with('\'') && text.ends_with('\'') && text.len() >= 2)
        || (text.starts_with('"') && text.ends_with('"') && text.len() >= 2)
    {
        return Yaml::Str(unquote(text));
    }
    match text {
        "true" | "True" | "TRUE" => return Yaml::Bool(true),
        "false" | "False" | "FALSE" => return Yaml::Bool(false),
        "null" | "Null" | "NULL" | "~" => return Yaml::Null,
        _ => {}
    }
    if let Ok(value) = text.parse::<i64>() {
        return Yaml::Int(value);
    }
    if (text.contains('.') || text.contains('e') || text.contains('E'))
        && text.parse::<f64>().is_ok()
    {
        return Yaml::Float(text.parse::<f64>().unwrap());
    }
    Yaml::Str(text.to_string())
}

fn parse_flow_map(body: &str) -> Yaml {
    let mut entries = Vec::new();
    for part in split_flow(body) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((key, value)) = split_map_entry(part) {
            entries.push((key, parse_scalar(&value)));
        }
    }
    Yaml::Map(entries)
}

fn parse_flow_seq(body: &str) -> Yaml {
    Yaml::Seq(
        split_flow(body)
            .into_iter()
            .map(|part| parse_scalar(part.trim()))
            .collect(),
    )
}

fn split_flow(body: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quote: Option<u8> = None;
    let mut start = 0;
    let bytes = body.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        } else if byte == b',' {
            parts.push(&body[start..index]);
            start = index + 1;
        }
        index += 1;
    }
    if start < body.len() {
        parts.push(&body[start..]);
    }
    parts
}

fn unquote(text: &str) -> String {
    if text.len() >= 2 {
        let bytes = text.as_bytes();
        let first = bytes[0];
        let last = bytes[text.len() - 1];
        if first == last && (first == b'\'' || first == b'"') {
            let inner = &text[1..text.len() - 1];
            if first == b'\'' {
                return inner.replace("''", "'");
            }
            return unescape_double(inner);
        }
    }
    text.to_string()
}

fn unescape_double(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => result.push('\n'),
                Some('t') => result.push('\t'),
                Some('r') => result.push('\r'),
                Some('"') => result.push('"'),
                Some('\\') => result.push('\\'),
                Some(other) => result.push(other),
                None => result.push('\\'),
            }
        } else {
            result.push(c);
        }
    }
    result
}

/// The config merge: project wins, hashes merge key by key, arrays union.
pub fn merge(default: &Yaml, project: &Yaml) -> Yaml {
    match (default, project) {
        (Yaml::Null, _) => project.clone(),
        (_, Yaml::Null) => default.clone(),
        (Yaml::Map(default_entries), Yaml::Map(project_entries)) => {
            let mut result = default_entries.clone();
            for (key, value) in project_entries {
                if let Some(existing) = result.iter_mut().find(|(k, _)| k == key) {
                    existing.1 = merge(&existing.1, value);
                } else {
                    result.push((key.clone(), value.clone()));
                }
            }
            Yaml::Map(result)
        }
        (Yaml::Seq(default_items), Yaml::Seq(project_items)) => {
            let mut result = default_items.clone();
            for item in project_items {
                if !result.contains(item) {
                    result.push(item.clone());
                }
            }
            Yaml::Seq(result)
        }
        _ => project.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_maps_sequences_and_scalars() {
        let document = parse("a: 1\nb:\n  - x\n  - y\nc:\n  d: true\n  e: 1.5\n");
        assert_eq!(document.get("a").and_then(Yaml::as_i64), Some(1));
        assert_eq!(
            document.get("b").map(Yaml::string_list),
            Some(vec!["x".to_string(), "y".to_string()])
        );
        assert_eq!(
            document
                .get("c")
                .and_then(|c| c.get("d"))
                .and_then(Yaml::as_bool),
            Some(true)
        );
        assert_eq!(
            document
                .get("c")
                .and_then(|c| c.get("e"))
                .and_then(Yaml::as_f64),
            Some(1.5)
        );
    }

    #[test]
    fn merge_unions_arrays_and_merges_maps() {
        let default = parse("a: 1\nlist:\n  - x\nmap:\n  one: 1\n");
        let project = parse("list:\n  - y\nmap:\n  two: 2\n");
        let merged = merge(&default, &project);
        assert_eq!(merged.get("a").and_then(Yaml::as_i64), Some(1));
        assert_eq!(merged.get("list").map(Yaml::string_list).unwrap().len(), 2);
        assert_eq!(
            merged
                .get("map")
                .and_then(|m| m.get("one"))
                .and_then(Yaml::as_i64),
            Some(1)
        );
        assert_eq!(
            merged
                .get("map")
                .and_then(|m| m.get("two"))
                .and_then(Yaml::as_i64),
            Some(2)
        );
    }

    #[test]
    fn a_missing_project_keeps_the_defaults() {
        let default = parse("a: 1\n");
        assert_eq!(
            merge(&default, &Yaml::Null).get("a").and_then(Yaml::as_i64),
            Some(1)
        );
        assert_eq!(
            merge(&Yaml::Null, &default).get("a").and_then(Yaml::as_i64),
            Some(1)
        );
    }
}
