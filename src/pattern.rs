// A small gitignore-style matcher. The common shapes are answered by
// comparing the glob directly against the candidate path.

#[derive(Clone, Debug)]
struct Rule {
    positive: bool,
    directory_only: bool,
    shebang: Option<String>,
    /// Match the whole candidate path rather than only its last component.
    whole_path: bool,
    glob: Glob,
    /// The directory a nested .gitignore lives in, without a trailing slash;
    /// empty for rules that apply from the root. A scoped rule only sees paths
    /// inside that directory, relative to it.
    base: String,
}

/// A glob compiled once. Most patterns are a plain name or `*.ext`, which
/// need no glob matching at all.
#[derive(Clone, Debug)]
enum Glob {
    Literal(String),
    /// `*` followed by a plain suffix, matched against a last component
    /// (which has no `/` for the `*` to stop at).
    Suffix(String),
    General(Compiled),
}

/// A general glob as chars, and as bytes when it is ASCII.
#[derive(Clone, Debug)]
struct Compiled {
    chars: Vec<char>,
    bytes: Option<Vec<u8>>,
}

impl Compiled {
    fn new(pattern: &str) -> Compiled {
        Compiled {
            chars: pattern.chars().collect(),
            bytes: pattern.is_ascii().then(|| pattern.as_bytes().to_vec()),
        }
    }

    /// ASCII text is matched byte by byte, which is the same as matching it
    /// by char; anything else is collected into chars first.
    fn matches(&self, text: &str) -> bool {
        match &self.bytes {
            Some(bytes) if text.is_ascii() => glob(bytes, text.as_bytes()),
            _ => {
                let text: Vec<char> = text.chars().collect();
                glob(&self.chars, &text)
            }
        }
    }
}

impl Glob {
    fn new(pattern: &str, whole_path: bool) -> Glob {
        let plain = |text: &str| !text.contains(['*', '?', '[']);
        if plain(pattern) {
            return Glob::Literal(pattern.to_string());
        }
        if let Some(suffix) = pattern.strip_prefix('*')
            && !whole_path
            && plain(suffix)
        {
            return Glob::Suffix(suffix.to_string());
        }
        Glob::General(Compiled::new(pattern))
    }

    fn matches(&self, text: &str) -> bool {
        match self {
            Glob::Literal(literal) => literal == text,
            Glob::Suffix(suffix) => text.ends_with(suffix.as_str()),
            Glob::General(compiled) => compiled.matches(text),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PatternSet {
    rules: Vec<Rule>,
}

impl PatternSet {
    pub fn new(patterns: &[String]) -> PatternSet {
        let mut set = PatternSet::default();
        for pattern in patterns {
            set.add(pattern);
        }
        set
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn add(&mut self, pattern: &str) {
        self.add_within(pattern, "");
    }

    /// Adds a rule that applies inside `base` only, as a line of the
    /// .gitignore in that directory does.
    pub fn add_within(&mut self, pattern: &str, base: &str) {
        let text = pattern.trim();
        if text.is_empty() {
            return;
        }
        if let Some(shebang) = text.strip_prefix("#!:") {
            self.rules.push(Rule {
                positive: true,
                directory_only: false,
                shebang: Some(shebang.to_string()),
                whole_path: false,
                glob: Glob::Literal(String::new()),
                base: String::new(),
            });
            return;
        }
        if text.starts_with('#') {
            return;
        }

        let mut positive = true;
        let mut text = text;
        if let Some(rest) = text.strip_prefix('!') {
            positive = false;
            text = rest;
        }
        let directory_only = text.ends_with('/');
        if directory_only {
            text = &text[..text.len() - 1];
        }
        let anchored = text.starts_with('/');
        if anchored {
            text = &text[1..];
        }
        if text.is_empty() {
            return;
        }
        let whole_path = anchored || text.contains('/');
        self.rules.push(Rule {
            positive,
            directory_only,
            shebang: None,
            whole_path,
            glob: Glob::new(text, whole_path),
            base: base.trim_matches('/').to_string(),
        });
    }

    /// Whether the last rule matching `path` (or one of its ancestors) is
    /// positive, or `None` when no rule matches: later rules override
    /// earlier ones, as in a gitignore file.
    fn last_match(&self, path: &str, directory: bool, first_line: Option<&str>) -> Option<bool> {
        let mut result = None;
        for rule in &self.rules {
            for (candidate, is_directory) in ancestors_of(path, directory) {
                let candidate = if rule.base.is_empty() {
                    candidate
                } else {
                    match candidate
                        .strip_prefix(rule.base.as_str())
                        .and_then(|rest| rest.strip_prefix('/'))
                    {
                        Some(rest) if !rest.is_empty() => rest,
                        _ => continue,
                    }
                };
                let matched = if let Some(shebang) = &rule.shebang {
                    first_line.is_some_and(|line| {
                        line.starts_with("#!") && line.contains(shebang.as_str())
                    })
                } else if rule.directory_only && !is_directory {
                    false
                } else if rule.whole_path {
                    rule.glob.matches(candidate)
                } else {
                    let base = candidate.rsplit('/').next().unwrap_or(candidate);
                    rule.glob.matches(base)
                };
                if matched {
                    result = Some(rule.positive);
                }
            }
        }
        result
    }

    pub fn allows(&self, path: &str, directory: bool, first_line: Option<&str>) -> bool {
        self.rules.is_empty() || self.last_match(path, directory, first_line) == Some(true)
    }

    pub fn ignores(&self, path: &str, directory: bool, first_line: Option<&str>) -> bool {
        self.last_match(path, directory, first_line) == Some(true)
    }
}

/// Each directory above `path`, then `path` itself, with whether it is a
/// directory.
fn ancestors_of(path: &str, directory: bool) -> impl Iterator<Item = (&str, bool)> {
    path.match_indices('/')
        .map(move |(index, _)| (&path[..index], true))
        .chain(std::iter::once((path, directory)))
}

pub fn glob_match(pattern: &str, text: &str) -> bool {
    Compiled::new(pattern).matches(text)
}

/// A unit of a glob: a byte of ASCII text or a char of anything else.
trait Unit: Copy + Ord + From<u8> {}
impl Unit for u8 {}
impl Unit for char {}

fn is<T: Unit>(unit: T, byte: u8) -> bool {
    unit == T::from(byte)
}

fn glob<T: Unit>(pattern: &[T], text: &[T]) -> bool {
    let Some(&first) = pattern.first() else {
        return text.is_empty();
    };
    let slash = |unit: &T| is(*unit, b'/');
    if is(first, b'*') {
        if pattern.get(1).is_some_and(|unit| is(*unit, b'*')) {
            if pattern.get(2).is_some_and(slash) {
                let rest = &pattern[3..];
                return glob(rest, text)
                    || (0..text.len())
                        .any(|index| slash(&text[index]) && glob(rest, &text[index + 1..]));
            }
            return (0..=text.len()).any(|index| glob(&pattern[2..], &text[index..]));
        }
        let mut index = 0;
        loop {
            if glob(&pattern[1..], &text[index..]) {
                return true;
            }
            if index >= text.len() || slash(&text[index]) {
                return false;
            }
            index += 1;
        }
    }
    if is(first, b'?') {
        return !text.is_empty() && !slash(&text[0]) && glob(&pattern[1..], &text[1..]);
    }
    if is(first, b'[') {
        return bracket(pattern, text);
    }
    !text.is_empty() && text[0] == first && glob(&pattern[1..], &text[1..])
}

/// A `[...]` class at the start of `pattern`, then the rest of the glob.
fn bracket<T: Unit>(pattern: &[T], text: &[T]) -> bool {
    let Some(&target) = text.first() else {
        return false;
    };
    if is(target, b'/') {
        return false;
    }
    let mut index = 1;
    let negated = pattern
        .get(index)
        .is_some_and(|unit| is(*unit, b'!') || is(*unit, b'^'));
    if negated {
        index += 1;
    }
    let mut matched = false;
    let mut first = true;
    while index < pattern.len() {
        if is(pattern[index], b']') && !first {
            break;
        }
        if pattern.get(index + 1).is_some_and(|unit| is(*unit, b'-'))
            && pattern.get(index + 2).is_some_and(|unit| !is(*unit, b']'))
        {
            if pattern[index] <= target && target <= pattern[index + 2] {
                matched = true;
            }
            index += 3;
        } else {
            if pattern[index] == target {
                matched = true;
            }
            index += 1;
        }
        first = false;
    }
    if index >= pattern.len() {
        return false;
    }
    matched != negated && glob(&pattern[index + 1..], &text[1..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gitignore_shapes() {
        let set = PatternSet::new(&["*.png".to_string(), "!keep.png".to_string()]);
        assert!(set.ignores("a/b/x.png", false, None));
        assert!(!set.ignores("a/b/keep.png", false, None));
        assert!(!set.ignores("a/b/x.rb", false, None));
    }

    #[test]
    fn directories_and_ancestors() {
        let set = PatternSet::new(&[".git/".to_string()]);
        assert!(set.ignores("project/.git", true, None));
        assert!(set.ignores("project/.git/config", false, None));
        assert!(!set.ignores("project/.gitignore", false, None));
    }

    #[test]
    fn glob_basics() {
        assert!(glob_match("*.rs", "main.rs"));
        assert!(!glob_match("*.rs", "src/main.rs"));
        assert!(glob_match("src/*.rs", "src/lib.rs"));
        assert!(!glob_match("src/*.rs", "src/nested/lib.rs"));
        assert!(glob_match("src/**/*.rs", "src/nested/lib.rs"));
        assert!(glob_match("**/*.rs", "lib.rs"));
        assert!(glob_match("file?.txt", "file1.txt"));
        assert!(glob_match("[ab]c", "bc"));
        assert!(!glob_match("[!ab]c", "bc"));
    }

    #[test]
    fn include_rules_allow_only_a_positive_match() {
        let allow = PatternSet::new(&["*.rb".to_string()]);
        assert!(allow.allows("a/x.rb", false, None));
        assert!(!allow.allows("a/x.txt", false, None));
        assert!(PatternSet::default().allows("anything", false, None));
    }
}
