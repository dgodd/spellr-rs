// The merged configuration and the checks the command line runs on it.

use crate::file::File;
use crate::paths::Library;
use crate::pattern::PatternSet;
use crate::wordlist::Wordlist;
use crate::yaml::{self, Yaml};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Language {
    pub name: String,
    pub key: String,
    addable: bool,
    name_matcher: PatternSet,
    shebang_matcher: PatternSet,
    match_all: bool,
    wordlists: Vec<Arc<Wordlist>>,
}

struct LanguageSpec {
    name: String,
    key: String,
    includes: Vec<String>,
    hashbangs: Vec<String>,
    locales: Vec<String>,
    addable: bool,
}

impl Language {
    fn new(spec: LanguageSpec, pwd: &Path, library: &Library) -> Language {
        let LanguageSpec {
            name,
            key,
            includes,
            hashbangs,
            locales,
            addable,
        } = spec;
        let name_matcher = PatternSet::new(&includes);
        let shebang_patterns: Vec<String> = hashbangs
            .iter()
            .map(|hashbang| format!("#!:{hashbang}"))
            .collect();
        let shebang_matcher = PatternSet::new(&shebang_patterns);
        let match_all = includes.is_empty() && hashbangs.is_empty();

        let mut wordlists = Vec::new();
        let relative = library.wordlist(&name);
        if library.exists(&relative) {
            wordlists.push(Arc::new(Wordlist::bundled(library, relative)));
        }
        for locale in &locales {
            let relative = library.locale_wordlist(&name, locale);
            if library.exists(&relative) {
                wordlists.push(Arc::new(Wordlist::bundled(library, relative)));
            }
        }
        let project = pwd.join(".spellr_wordlists").join(format!("{name}.txt"));
        wordlists.push(Arc::new(Wordlist::project(project, name.clone())));

        Language {
            name,
            key,
            addable,
            name_matcher,
            shebang_matcher,
            match_all,
            wordlists,
        }
    }

    pub fn addable(&self) -> bool {
        self.addable
    }

    pub fn wordlists(&self) -> &[Arc<Wordlist>] {
        &self.wordlists
    }

    pub fn project_wordlist(&self) -> &Arc<Wordlist> {
        self.wordlists.last().unwrap()
    }

    pub fn matches(&self, file: &File) -> bool {
        if self.match_all {
            return true;
        }
        let path = file.relative_path();
        if !self.name_matcher.is_empty() && self.name_matcher.allows(path, false, None) {
            return true;
        }
        if self.shebang_matcher.is_empty() {
            return false;
        }
        self.shebang_matcher.allows(path, false, file.first_line())
    }
}

pub struct Config {
    pub pwd: PathBuf,
    pub suppress_file_rules: bool,
    pub dry_run: bool,
    pub parallel: bool,
    pub word_minimum_length: usize,
    pub key_heuristic_weight: i32,
    pub key_minimum_length: usize,
    pub includes: Vec<String>,
    pub excludes: Vec<String>,
    pub languages: Vec<Language>,
    pub library: Library,
}

impl Config {
    pub fn new(pwd: PathBuf, config_file: Option<PathBuf>) -> Config {
        let library = Library::from_env();
        let config_file = config_file.unwrap_or_else(|| pwd.join(".spellr.yml"));

        let defaults = library
            .read(&library.default_config())
            .map(|bytes| yaml::parse(&String::from_utf8_lossy(bytes.as_ref())))
            .unwrap_or(Yaml::Null);
        let project = std::fs::read(&config_file)
            .ok()
            .map(|bytes| yaml::parse(&String::from_utf8_lossy(&bytes)))
            .unwrap_or(Yaml::Null);
        let merged = yaml::merge(&defaults, &project);

        let word_minimum_length = int_value(&merged, "word_minimum_length", 3).max(1) as usize;
        let key_heuristic_weight = int_value(&merged, "key_heuristic_weight", 5);
        let key_minimum_length = int_value(&merged, "key_minimum_length", 6).max(1) as usize;
        let includes = string_list(merged.get("includes"));
        let excludes = string_list(merged.get("excludes"));

        let mut languages = Vec::new();
        if let Some(Yaml::Map(definitions)) = merged.get("languages") {
            for (name, arguments) in definitions {
                let mut key = name
                    .chars()
                    .next()
                    .map(String::from)
                    .unwrap_or_else(|| name.clone());
                let mut language_includes = Vec::new();
                let mut hashbangs = Vec::new();
                let mut locales = Vec::new();
                let mut addable = true;
                if let Yaml::Map(entries) = arguments {
                    let get = |key: &str| {
                        entries
                            .iter()
                            .find(|(k, _)| k == key)
                            .map(|(_, value)| value)
                    };
                    if let Some(explicit) = get("key").and_then(Yaml::as_str) {
                        key = explicit.to_string();
                    }
                    language_includes = string_list(get("includes"));
                    hashbangs = string_list(get("hashbangs"));
                    if let Some(locale) = get("locale") {
                        match locale {
                            Yaml::Seq(items) => {
                                locales = items
                                    .iter()
                                    .filter_map(|item| item.as_str().map(str::to_string))
                                    .collect();
                            }
                            Yaml::Str(one) => locales = vec![one.clone()],
                            _ => {}
                        }
                    }
                    if let Some(value) = get("addable").and_then(Yaml::as_bool) {
                        addable = value;
                    }
                }
                languages.push(Language::new(
                    LanguageSpec {
                        name: name.clone(),
                        key,
                        includes: language_includes,
                        hashbangs,
                        locales,
                        addable,
                    },
                    &pwd,
                    &library,
                ));
            }
        }

        Config {
            pwd,
            suppress_file_rules: false,
            dry_run: false,
            parallel: true,
            word_minimum_length,
            key_heuristic_weight,
            key_minimum_length,
            includes,
            excludes,
            languages,
            library,
        }
    }

    pub fn languages_for(&self, file: &File) -> Vec<&Language> {
        self.languages
            .iter()
            .filter(|language| language.matches(file))
            .collect()
    }

    pub fn wordlists_for(&self, file: &File) -> Vec<Arc<Wordlist>> {
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        for language in self.languages_for(file) {
            for wordlist in language.wordlists() {
                if seen.insert(wordlist.label.clone()) {
                    result.push(wordlist.clone());
                }
            }
        }
        // Biggest first so a known word usually short-circuits in `known_in`.
        // Asking for the size loads the wordlist, trading laziness for that
        // ordering.
        result.sort_by_key(|wordlist| std::cmp::Reverse(wordlist.byte_len()));
        result
    }

    pub fn validation_errors(&self, interactive: bool, stdin_is_tty: bool) -> Vec<String> {
        let mut errors = Vec::new();
        if interactive && self.parallel {
            errors.push("CLI error: --interactive is incompatible with --parallel".to_string());
        }
        if interactive && !stdin_is_tty {
            errors.push(
                "CLI error: --interactive is unavailable in a non-interactive terminal".to_string(),
            );
        }

        let mut groups: Vec<(String, Vec<&Language>)> = Vec::new();
        for language in &self.languages {
            if !language.addable() {
                continue;
            }
            if let Some(group) = groups.iter_mut().find(|(key, _)| *key == language.key) {
                group.1.push(language);
            } else {
                groups.push((language.key.clone(), vec![language]));
            }
        }
        for (key, group) in groups {
            if group.len() > 1 {
                let names = group
                    .iter()
                    .map(|language| language.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" & ");
                errors.push(format!(
                    "Config error: {names} share the same language key ({key}). Please define one to be different with `key:`"
                ));
            }
        }
        for language in &self.languages {
            if language.key.chars().count() > 1 {
                errors.push(format!(
                    "Config error: {} defines a key that is too long ({}). Please change it to be a single character",
                    language.name, language.key
                ));
            }
        }
        errors
    }
}

fn int_value(document: &Yaml, key: &str, fallback: i64) -> i32 {
    document.get(key).and_then(Yaml::as_i64).unwrap_or(fallback) as i32
}

fn string_list(value: Option<&Yaml>) -> Vec<String> {
    value.map(Yaml::string_list).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_defaults_load() {
        let config = Config::new(PathBuf::from("/tmp/spellr-rs-no-such-dir"), None);
        let names: Vec<&str> = config
            .languages
            .iter()
            .map(|language| language.name.as_str())
            .collect();
        assert!(names.contains(&"english"));
        assert!(names.contains(&"ruby"));
        assert!(config.excludes.contains(&".git/".to_string()));
        assert_eq!(config.word_minimum_length, 3);
        assert_eq!(config.key_minimum_length, 6);
    }

    #[test]
    fn project_values_override_defaults() {
        let dir = std::env::temp_dir().join("spellr-rs-config-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(".spellr.yml"),
            "word_minimum_length: 2\nincludes:\n  - '*.*'\nlanguages:\n  french: {}\n",
        )
        .unwrap();
        let config = Config::new(dir.clone(), None);
        assert_eq!(config.word_minimum_length, 2);
        assert!(config.includes.contains(&"*.*".to_string()));
        assert!(
            config
                .languages
                .iter()
                .any(|language| language.name == "french")
        );
        assert!(
            config
                .languages
                .iter()
                .any(|language| language.name == "english")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn config_with(name: &str, body: &str) -> Config {
        let dir = crate::test_support::temp_dir(name);
        std::fs::write(dir.join(".spellr.yml"), body).expect("write the config");
        Config::new(dir, None)
    }

    #[test]
    fn project_arrays_and_language_maps_merge() {
        let config = config_with(
            "config-merge",
            "includes:\n  - '*.*'\nexcludes:\n  - '*.rb'\nlanguages:\n  french: {}\n",
        );
        assert!(config.includes.contains(&"*.*".to_string()));
        assert!(config.excludes.contains(&"*.rb".to_string()));
        let names: Vec<&str> = config
            .languages
            .iter()
            .map(|language| language.name.as_str())
            .collect();
        assert!(names.contains(&"french"));
        assert!(names.contains(&"english"));
    }

    #[test]
    fn rejects_conflicting_implicit_keys() {
        let config = config_with("config-conflict", "languages:\n  ruby: {}\n  russian: {}\n");
        let errors = config.validation_errors(false, true);
        assert!(errors.contains(&"Config error: ruby & russian share the same language key (r). Please define one to be different with `key:`".to_string()));
    }

    #[test]
    fn rejects_conflicting_explicit_keys() {
        let config = config_with(
            "config-conflict-explicit",
            "languages:\n  english: {}\n  spanish:\n    key: e\n",
        );
        let errors = config.validation_errors(false, true);
        assert!(errors.contains(&"Config error: english & spanish share the same language key (e). Please define one to be different with `key:`".to_string()));
    }

    #[test]
    fn rejects_multicharacter_keys() {
        let config = config_with(
            "config-long-keys",
            "languages:\n  english:\n    key: en\n  ruby:\n    key: ru\n",
        );
        assert_eq!(
            config.validation_errors(false, true),
            vec![
                "Config error: english defines a key that is too long (en). Please change it to be a single character".to_string(),
                "Config error: ruby defines a key that is too long (ru). Please change it to be a single character".to_string(),
            ]
        );
    }

    #[test]
    fn interactive_cannot_combine_with_parallel() {
        let config = config_with("config-interactive", "");
        assert_eq!(
            config.validation_errors(true, true),
            vec!["CLI error: --interactive is incompatible with --parallel".to_string()]
        );
    }

    #[test]
    fn interactive_needs_a_terminal() {
        let mut config = config_with("config-terminal", "");
        config.parallel = false;
        assert_eq!(
            config.validation_errors(true, false),
            vec![
                "CLI error: --interactive is unavailable in a non-interactive terminal".to_string()
            ]
        );
    }

    #[test]
    fn wordlists_for_a_file_are_unique() {
        let dir = crate::test_support::temp_dir("config-wordlists");
        let ruby = dir.join("example.rb");
        let text = dir.join("example.txt");
        std::fs::write(&ruby, "").expect("write the ruby fixture");
        std::fs::write(&text, "").expect("write the text fixture");
        let config = Config::new(dir.clone(), None);

        let ruby_file = crate::file::File::new(ruby, dir.clone());
        let ruby_labels: Vec<String> = config
            .wordlists_for(&ruby_file)
            .iter()
            .map(|wordlist| wordlist.label.clone())
            .collect();
        assert!(ruby_labels.iter().any(|label| label.ends_with("ruby.txt")));
        assert!(
            ruby_labels
                .iter()
                .any(|label| label.ends_with("english.txt"))
        );
        let mut unique = ruby_labels.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ruby_labels.len());

        let text_file = crate::file::File::new(text, dir);
        let text_labels: Vec<String> = config
            .wordlists_for(&text_file)
            .iter()
            .map(|wordlist| wordlist.label.clone())
            .collect();
        assert!(!text_labels.iter().any(|label| label.ends_with("ruby.txt")));
    }
}
