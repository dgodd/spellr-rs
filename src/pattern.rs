// A small gitignore-style matcher. The common shapes are answered by
// comparing the glob directly against the candidate path.

#[derive(Clone, Debug)]
struct Rule {
    positive: bool,
    directory_only: bool,
    shebang: Option<String>,
    pattern: String,
    /// The pattern compiled once, so matching does not collect it again.
    pattern_chars: Vec<char>,
    anchored: bool,
    /// The directory a nested .gitignore lives in, without a trailing slash;
    /// empty for rules that apply from the root. A scoped rule only sees paths
    /// inside that directory, relative to it.
    base: String,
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
                pattern: String::new(),
                pattern_chars: Vec::new(),
                anchored: false,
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
        self.rules.push(Rule {
            positive,
            directory_only,
            shebang: None,
            pattern: text.to_string(),
            pattern_chars: text.chars().collect(),
            anchored,
            base: base.trim_matches('/').to_string(),
        });
    }

    /// Whether the last rule matching `path` (or one of its ancestors) is
    /// positive, or `None` when no rule matches: later rules override
    /// earlier ones, as in a gitignore file.
    fn last_match(&self, path: &str, directory: bool, first_line: Option<&str>) -> Option<bool> {
        let candidates = ancestors_of(path, directory);
        let mut result = None;
        for rule in &self.rules {
            for &(candidate, is_directory) in &candidates {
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
                } else if rule.anchored || rule.pattern.contains('/') {
                    glob_match_chars(&rule.pattern_chars, candidate)
                } else {
                    let base = candidate.rsplit('/').next().unwrap_or(candidate);
                    glob_match_chars(&rule.pattern_chars, base)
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

fn ancestors_of(path: &str, directory: bool) -> Vec<(&str, bool)> {
    let mut found = Vec::new();
    for (index, byte) in path.bytes().enumerate() {
        if byte == b'/' {
            found.push((&path[..index], true));
        }
    }
    found.push((path, directory));
    found
}

pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    glob_match_chars(&pattern, text)
}

fn glob_match_chars(pattern: &[char], text: &str) -> bool {
    let text: Vec<char> = text.chars().collect();
    glob(pattern, &text)
}

fn glob(pattern: &[char], text: &[char]) -> bool {
    if pattern.is_empty() {
        return text.is_empty();
    }
    match pattern[0] {
        '*' => {
            if pattern.get(1) == Some(&'*') {
                if pattern.get(2) == Some(&'/') {
                    if glob(&pattern[3..], text) {
                        return true;
                    }
                    for index in 0..text.len() {
                        if text[index] == '/' && glob(&pattern[3..], &text[index + 1..]) {
                            return true;
                        }
                    }
                    false
                } else {
                    for index in 0..=text.len() {
                        if glob(&pattern[2..], &text[index..]) {
                            return true;
                        }
                    }
                    false
                }
            } else {
                let mut index = 0;
                loop {
                    if glob(&pattern[1..], &text[index..]) {
                        return true;
                    }
                    if index >= text.len() || text[index] == '/' {
                        return false;
                    }
                    index += 1;
                }
            }
        }
        '?' => !text.is_empty() && text[0] != '/' && glob(&pattern[1..], &text[1..]),
        '[' => {
            if text.is_empty() || text[0] == '/' {
                return false;
            }
            let mut index = 1;
            let mut negated = false;
            if pattern.get(index) == Some(&'!') || pattern.get(index) == Some(&'^') {
                negated = true;
                index += 1;
            }
            let mut matched = false;
            let mut first = true;
            while index < pattern.len() {
                if pattern[index] == ']' && !first {
                    break;
                }
                if pattern.get(index + 1) == Some(&'-')
                    && pattern.get(index + 2).is_some_and(|c| *c != ']')
                {
                    let low = pattern[index];
                    let high = pattern[index + 2];
                    if text[0] >= low && text[0] <= high {
                        matched = true;
                    }
                    index += 3;
                } else {
                    if pattern[index] == text[0] {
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
        literal => !text.is_empty() && text[0] == literal && glob(&pattern[1..], &text[1..]),
    }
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
