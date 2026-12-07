// The files to check: everything under the working directory, honouring the
// configured excludes and includes and git's ignore files (see gitignore.rs).

use crate::config::Config;
use crate::file::{relative_path, File};
use crate::gitignore::GitIgnore;
use crate::pattern::PatternSet;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn list(patterns: &[String], config: &Config) -> Vec<Arc<File>> {
    let root = config.pwd.clone();
    let mut ignore = Ignore::new(config);
    let allow = if config.suppress_file_rules {
        PatternSet::default()
    } else {
        PatternSet::new(&config.includes)
    };

    let mut candidates: Vec<PathBuf> = Vec::new();
    if patterns.is_empty() {
        collect_directory(&root, &root, &mut candidates, &mut ignore);
    } else {
        for pattern in patterns {
            expand(pattern, &root, &mut candidates, &mut ignore);
        }
    }

    let mut chosen = Vec::new();
    let mut seen = HashSet::new();
    for path in candidates {
        let key = path.to_string_lossy().into_owned();
        if !seen.insert(key) {
            continue;
        }
        let relative = relative_path(&path, &root);
        if ignore.ignores_file(&path, &relative) {
            continue;
        }
        if !allow.is_empty() && !allow.allows(&relative, false, None) {
            continue;
        }
        chosen.push(path);
    }
    chosen.sort_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
    chosen
        .into_iter()
        .map(|path| Arc::new(File::new(path, root.clone())))
        .collect()
}

/// The configured excludes and git's ignore rules, kept apart as the Ruby
/// gem keeps them: a path is skipped if either ignores it, so a `!` line in a
/// .gitignore cannot bring back a configured exclude. Both are off with
/// `suppress_file_rules`.
struct Ignore {
    excludes: PatternSet,
    git: Option<GitIgnore>,
}

impl Ignore {
    fn new(config: &Config) -> Ignore {
        if config.suppress_file_rules {
            return Ignore {
                excludes: PatternSet::default(),
                git: None,
            };
        }
        Ignore {
            excludes: PatternSet::new(&config.excludes),
            git: Some(GitIgnore::new(&config.pwd)),
        }
    }

    /// Called on entering a directory, before its children are judged.
    fn enter_directory(&mut self, directory: &Path) {
        if let Some(git) = &mut self.git {
            git.load_directory(directory);
        }
    }

    fn ignores_directory(&self, relative: &str) -> bool {
        self.ignores(relative, true)
    }

    fn ignores_file(&mut self, path: &Path, relative: &str) -> bool {
        if let Some(git) = &mut self.git {
            git.load_ancestors(path);
        }
        self.ignores(relative, false)
    }

    fn ignores(&self, relative: &str, directory: bool) -> bool {
        self.excludes.ignores(relative, directory, None)
            || self
                .git
                .as_ref()
                .is_some_and(|git| git.ignores(relative, directory))
    }
}

fn collect_directory(
    directory: &Path,
    root: &Path,
    result: &mut Vec<PathBuf>,
    ignore: &mut Ignore,
) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    ignore.enter_directory(directory);
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    for path in paths {
        let relative = relative_path(&path, root);
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            result.push(path);
        } else if metadata.is_dir() {
            if ignore.ignores_directory(&relative) {
                continue;
            }
            collect_directory(&path, root, result, ignore);
        } else {
            result.push(path);
        }
    }
}

fn expand(pattern: &str, root: &Path, result: &mut Vec<PathBuf>, ignore: &mut Ignore) {
    let absolute = if pattern.starts_with('/') {
        PathBuf::from(pattern)
    } else {
        root.join(pattern)
    };
    if let Ok(metadata) = std::fs::symlink_metadata(&absolute) {
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            collect_directory(&absolute, root, result, ignore);
        } else {
            result.push(absolute);
        }
        return;
    }

    let mut all = Vec::new();
    walk_all(root, &mut all);
    let absolute_text = absolute.to_string_lossy().into_owned();
    if pattern.starts_with('/') || pattern.contains('/') {
        for path in all {
            let text = path.to_string_lossy();
            if crate::pattern::glob_match(&absolute_text, &text) {
                result.push(path);
            }
        }
    } else {
        for path in all {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if crate::pattern::glob_match(pattern, &name) {
                result.push(path);
            }
        }
    }
}

fn walk_all(directory: &Path, result: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    for path in paths {
        result.push(path.clone());
        if let Ok(metadata) = std::fs::symlink_metadata(&path) {
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                walk_all(&path, result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::test_support::temp_dir;

    fn setup(name: &str) -> PathBuf {
        let dir = temp_dir(name);
        for file in ["foo.rb", "foo/bar.txt", "spec/foo_spec.rb"] {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).expect("create the directory");
            std::fs::write(path, "").expect("write the fixture");
        }
        dir
    }

    fn relative(dir: &Path, patterns: &[&str]) -> Vec<String> {
        let config = Config::new(dir.to_path_buf(), None);
        relative_with(&config, patterns)
    }

    fn relative_with(config: &Config, patterns: &[&str]) -> Vec<String> {
        let patterns: Vec<String> = patterns.iter().map(|pattern| pattern.to_string()).collect();
        let mut result: Vec<String> = list(&patterns, config)
            .iter()
            .map(|file| file.relative_path().to_string())
            .collect();
        result.sort();
        result
    }

    #[test]
    fn lists_everything() {
        let dir = setup("file-list-all");
        assert_eq!(
            relative(&dir, &[]),
            vec!["foo.rb", "foo/bar.txt", "spec/foo_spec.rb"]
        );
    }

    #[test]
    fn filters_with_a_glob() {
        let dir = setup("file-list-glob");
        assert_eq!(
            relative(&dir, &["*.rb"]),
            vec!["foo.rb", "spec/foo_spec.rb"]
        );
        assert_eq!(relative(&dir, &["*_spec.rb"]), vec!["spec/foo_spec.rb"]);
    }

    #[test]
    fn honours_gitignore_including_a_negation() {
        let dir = setup("file-list-gitignore");
        std::fs::write(dir.join(".gitignore"), "foo*\n!spec/foo*\n").expect("write .gitignore");
        assert_eq!(relative(&dir, &[]), vec![".gitignore", "spec/foo_spec.rb"]);
    }

    #[test]
    fn honours_nested_gitignores_and_info_exclude() {
        let dir = setup("file-list-nested-gitignore");
        std::fs::create_dir_all(dir.join(".jj/repo")).expect("create .jj");
        std::fs::write(dir.join(".jj/.gitignore"), "/*\n").expect("write .jj/.gitignore");
        std::fs::write(dir.join(".jj/repo/store"), "").expect("write the fixture");
        std::fs::write(dir.join("spec/.gitignore"), "*.rb\n").expect("write spec/.gitignore");
        std::fs::create_dir_all(dir.join(".git/info")).expect("create .git/info");
        std::fs::write(dir.join(".git/info/exclude"), "foo.rb\n").expect("write the exclude");
        assert_eq!(relative(&dir, &[]), vec!["foo/bar.txt", "spec/.gitignore"]);
        // a file named on the command line still sees its directory's rules
        assert!(relative(&dir, &["spec/foo_spec.rb"]).is_empty());
    }

    #[test]
    fn a_gitignore_negation_does_not_undo_an_exclude() {
        let dir = setup("file-list-negation-exclude");
        std::fs::write(dir.join(".spellr.yml"), "excludes:\n  - foo.rb\n").expect("write");
        std::fs::write(dir.join(".gitignore"), "!foo.rb\n").expect("write .gitignore");
        assert_eq!(
            relative(&dir, &[]),
            vec![
                ".gitignore",
                ".spellr.yml",
                "foo/bar.txt",
                "spec/foo_spec.rb"
            ]
        );
    }

    #[test]
    fn honours_excludes() {
        let dir = setup("file-list-excludes");
        std::fs::write(
            dir.join(".spellr.yml"),
            "excludes:\n  - foo.rb\n  - '*.txt'\n",
        )
        .expect("write the config");
        assert_eq!(relative(&dir, &[]), vec![".spellr.yml", "spec/foo_spec.rb"]);
    }

    #[test]
    fn suppress_file_rules_lists_everything_again() {
        let dir = setup("file-list-suppress");
        std::fs::write(
            dir.join(".spellr.yml"),
            "excludes:\n  - foo.rb\n  - '*.txt'\n",
        )
        .expect("write the config");
        let mut config = Config::new(dir.clone(), None);
        config.suppress_file_rules = true;
        assert_eq!(
            relative_with(&config, &[]),
            vec![".spellr.yml", "foo.rb", "foo/bar.txt", "spec/foo_spec.rb"]
        );
    }

    #[test]
    fn default_exclusions_apply_to_an_explicit_path() {
        let dir = temp_dir("file-list-default");
        std::fs::create_dir_all(dir.join(".git")).expect("create .git");
        std::fs::write(dir.join(".git/COMMIT_EDITMSG"), "").expect("write the fixture");
        assert!(relative(&dir, &[".git/COMMIT_EDITMSG"]).is_empty());
        let mut config = Config::new(dir.clone(), None);
        config.suppress_file_rules = true;
        assert_eq!(
            relative_with(&config, &[".git/COMMIT_EDITMSG"]),
            vec![".git/COMMIT_EDITMSG"]
        );
    }

    #[test]
    fn accepts_an_absolute_path() {
        let dir = setup("file-list-absolute");
        let absolute = dir.join("foo.rb").to_string_lossy().into_owned();
        assert_eq!(relative(&dir, &[&absolute]), vec!["foo.rb"]);
    }
}
