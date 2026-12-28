// The git ignore rules the Ruby gem's file walker (fast_ignore 0.17.4)
// honours: the global excludes file, .git/info/exclude, the root .gitignore
// and every nested .gitignore, each scoped to its own directory. Later rules
// win, so a nested file can override the root one.

use crate::file::relative_path;
use crate::pattern::PatternSet;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_INCLUDE_NESTING: u32 = 10;

pub struct GitIgnore {
    root: PathBuf,
    rules: PatternSet,
    loaded: HashSet<PathBuf>,
}

impl GitIgnore {
    pub fn new(root: &Path) -> GitIgnore {
        let mut gitignore = GitIgnore {
            root: root.to_path_buf(),
            rules: PatternSet::default(),
            loaded: HashSet::new(),
        };
        if let Some(global) = global_excludes_path(root, &|name| std::env::var(name).ok()) {
            gitignore.add_file(&global, "");
        }
        gitignore.add_file(&root.join(".git/info/exclude"), "");
        gitignore.add_file(&root.join(".gitignore"), "");
        gitignore.loaded.insert(root.to_path_buf());
        gitignore
    }

    /// Reads `directory/.gitignore` once, scoped to that directory.
    pub fn load_directory(&mut self, directory: &Path) {
        if !directory.starts_with(&self.root) || !self.loaded.insert(directory.to_path_buf()) {
            return;
        }
        let base = relative_path(directory, &self.root);
        self.add_file(&directory.join(".gitignore"), &base);
    }

    /// Reads the .gitignore of every directory between the root and `path`,
    /// for a file named on the command line rather than found by walking.
    pub fn load_ancestors(&mut self, path: &Path) {
        let mut directories: Vec<&Path> = path
            .ancestors()
            .skip(1)
            .take_while(|directory| directory.starts_with(&self.root))
            .collect();
        directories.reverse();
        for directory in directories {
            self.load_directory(directory);
        }
    }

    pub fn ignores(&self, relative: &str, directory: bool) -> bool {
        self.rules.ignores(relative, directory, None)
    }

    fn add_file(&mut self, path: &Path, base: &str) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        for line in text.lines() {
            let stripped = line.trim();
            if stripped.is_empty() || stripped.starts_with('#') {
                continue;
            }
            self.rules.add_within(stripped, base);
        }
    }
}

/// The global excludes file: `core.excludesFile` from the repository, global,
/// user or system git config, the first that sets it, else
/// `$XDG_CONFIG_HOME/git/ignore`. An empty setting means none.
fn global_excludes_path(root: &Path, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let env = |name: &str| env(name).filter(|value| !value.is_empty());
    let home = env("HOME").map(PathBuf::from);
    let config_home = env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|home| home.join(".config")));

    let mut configs = vec![root.join(".git/config")];
    match env("GIT_CONFIG_GLOBAL") {
        Some(global) => configs.push(expand_path(&global, root, home.as_deref())),
        None => {
            if let Some(home) = &home {
                configs.push(home.join(".gitconfig"));
            }
            if let Some(config_home) = &config_home {
                configs.push(config_home.join("git/config"));
            }
        }
    }
    let no_system = env("GIT_CONFIG_NOSYSTEM")
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "yes" | "on" | "true" | "1"
            )
        })
        .unwrap_or(false);
    if !no_system {
        let system =
            env("GIT_CONFIG_SYSTEM").unwrap_or_else(|| "/usr/local/etc/gitconfig".to_string());
        configs.push(expand_path(&system, root, home.as_deref()));
    }

    for config in &configs {
        if let Some(value) = config_excludes_file(config, home.as_deref(), 1) {
            let value = value.trim();
            if value.is_empty() {
                return None;
            }
            return Some(expand_path(value, root, home.as_deref()));
        }
    }
    config_home.map(|config_home| config_home.join("git/ignore"))
}

#[derive(PartialEq)]
enum Section {
    Core,
    Include,
    Other,
}

/// The last `core.excludesFile` a git config file sets, following
/// `[include] path`. Conditional `[includeIf]` sections are not followed.
fn config_excludes_file(path: &Path, home: Option<&Path>, nesting: u32) -> Option<String> {
    if nesting >= MAX_INCLUDE_NESTING {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let directory = path.parent().unwrap_or(Path::new("/"));
    let mut section = Section::Other;
    let mut value = None;
    for line in text.lines() {
        let mut line = line.trim();
        if line.starts_with('[') {
            let Some(end) = line.find(']') else {
                continue;
            };
            let header = line[1..end].trim().to_ascii_lowercase();
            section = match header.as_str() {
                "core" => Section::Core,
                "include" => Section::Include,
                _ => Section::Other,
            };
            line = line[end + 1..].trim();
        }
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, rest)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        if section == Section::Core && key == "excludesfile" {
            value = Some(config_value(rest));
        } else if section == Section::Include && key == "path" {
            let included = expand_path(&config_value(rest), directory, home);
            if let Some(found) = config_excludes_file(&included, home, nesting + 1) {
                value = Some(found);
            }
        }
    }
    value
}

/// A git config value: quotes removed, escapes applied, and a trailing
/// `#` or `;` comment outside quotes dropped.
fn config_value(raw: &str) -> String {
    let mut value = String::new();
    let mut quoted = false;
    let mut chars = raw.trim().chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some('b') => {
                    value.pop();
                }
                Some(other) => value.push(other),
                None => {}
            },
            '"' => quoted = !quoted,
            '#' | ';' if !quoted => break,
            _ => value.push(c),
        }
    }
    if quoted {
        value
    } else {
        value.trim_end().to_string()
    }
}

fn expand_path(path: &str, base: &Path, home: Option<&Path>) -> PathBuf {
    if let Some(home) = home {
        if path == "~" {
            return home.to_path_buf();
        }
        if let Some(rest) = path.strip_prefix("~/") {
            return home.join(rest);
        }
    }
    base.join(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_dir;
    use std::collections::HashMap;

    fn env_from(pairs: &[(&str, String)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect();
        move |name| map.get(name).cloned()
    }

    fn isolated_env(dir: &Path) -> Vec<(&'static str, String)> {
        vec![
            ("HOME", dir.join("home").to_string_lossy().into_owned()),
            ("GIT_CONFIG_NOSYSTEM", "1".to_string()),
        ]
    }

    #[test]
    fn defaults_to_the_xdg_ignore_file() {
        let dir = temp_dir("gitignore-default-global");
        let env = env_from(&isolated_env(&dir));
        assert_eq!(
            global_excludes_path(&dir, &env),
            Some(dir.join("home/.config/git/ignore"))
        );
        let mut pairs = isolated_env(&dir);
        pairs.push((
            "XDG_CONFIG_HOME",
            dir.join("xdg").to_string_lossy().into_owned(),
        ));
        assert_eq!(
            global_excludes_path(&dir, &env_from(&pairs)),
            Some(dir.join("xdg/git/ignore"))
        );
    }

    #[test]
    fn reads_excludes_file_from_the_global_config() {
        let dir = temp_dir("gitignore-global-config");
        std::fs::create_dir_all(dir.join("home")).expect("create home");
        std::fs::write(
            dir.join("home/.gitconfig"),
            "[user]\n\tname = x\n[core]\n\texcludesFile = \"~/my ignore\" # comment\n",
        )
        .expect("write the config");
        assert_eq!(
            global_excludes_path(&dir, &env_from(&isolated_env(&dir))),
            Some(dir.join("home/my ignore"))
        );
    }

    #[test]
    fn the_repository_config_wins_and_empty_means_none() {
        let dir = temp_dir("gitignore-repo-config");
        std::fs::create_dir_all(dir.join(".git")).expect("create .git");
        std::fs::create_dir_all(dir.join("home")).expect("create home");
        std::fs::write(dir.join("home/.gitconfig"), "[core]\nexcludesfile = ~/x\n")
            .expect("write the config");
        std::fs::write(dir.join(".git/config"), "[core]\n\texcludesfile =\n")
            .expect("write the config");
        assert_eq!(
            global_excludes_path(&dir, &env_from(&isolated_env(&dir))),
            None
        );
    }

    #[test]
    fn follows_include_paths() {
        let dir = temp_dir("gitignore-include");
        std::fs::create_dir_all(dir.join("home")).expect("create home");
        std::fs::write(
            dir.join("home/.gitconfig"),
            "[include]\n\tpath = extra.conf\n",
        )
        .expect("write the config");
        std::fs::write(
            dir.join("home/extra.conf"),
            "[core]\nexcludesfile = /tmp/ig\n",
        )
        .expect("write the config");
        assert_eq!(
            global_excludes_path(&dir, &env_from(&isolated_env(&dir))),
            Some(PathBuf::from("/tmp/ig"))
        );
    }

    #[test]
    fn nested_gitignores_are_scoped_to_their_directory() {
        let dir = temp_dir("gitignore-nested");
        std::fs::create_dir_all(dir.join("sub/deeper")).expect("create dirs");
        std::fs::write(dir.join(".gitignore"), "*.log\n").expect("write");
        std::fs::write(dir.join("sub/.gitignore"), "/*.txt\n!keep.log\n").expect("write");
        let mut gitignore = GitIgnore::new(&dir);
        gitignore.load_ancestors(&dir.join("sub/deeper/file"));
        assert!(gitignore.ignores("a.log", false));
        assert!(!gitignore.ignores("a.txt", false));
        assert!(gitignore.ignores("sub/a.txt", false));
        assert!(!gitignore.ignores("sub/deeper/a.txt", false));
        assert!(!gitignore.ignores("sub/keep.log", false));
        assert!(gitignore.ignores("keep.log", false));
        assert!(!gitignore.ignores("sub", true));
    }

    #[test]
    fn reads_info_exclude() {
        let dir = temp_dir("gitignore-info-exclude");
        std::fs::create_dir_all(dir.join(".git/info")).expect("create dirs");
        std::fs::write(
            dir.join(".git/info/exclude"),
            "# c\nscratch.json\n/.wiki/\n",
        )
        .expect("write");
        let gitignore = GitIgnore::new(&dir);
        assert!(gitignore.ignores("scratch.json", false));
        assert!(gitignore.ignores(".wiki", true));
        assert!(!gitignore.ignores("other.json", false));
    }
}
