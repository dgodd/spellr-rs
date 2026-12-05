// The files to check: everything under the working directory, honouring the
// configured excludes and includes and the project's .gitignore.

use crate::config::Config;
use crate::file::File;
use crate::pattern::PatternSet;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn list(patterns: &[String], config: &Config) -> Vec<Arc<File>> {
    let root = config.pwd.clone();
    let ignore = build_ignore_rules(config);
    let allow = if config.suppress_file_rules {
        PatternSet::default()
    } else {
        PatternSet::new(&config.includes)
    };

    let mut candidates: Vec<PathBuf> = Vec::new();
    if patterns.is_empty() {
        collect_directory(&root, &root, &mut candidates, &ignore, config);
    } else {
        for pattern in patterns {
            expand(pattern, &root, &mut candidates, &ignore, config);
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
        if !config.suppress_file_rules && ignore.ignores(&relative, false, None) {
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

fn build_ignore_rules(config: &Config) -> PatternSet {
    if config.suppress_file_rules {
        return PatternSet::default();
    }
    let mut patterns = config.excludes.clone();
    let gitignore = config.pwd.join(".gitignore");
    if let Ok(text) = std::fs::read_to_string(&gitignore) {
        for line in text.lines() {
            let stripped = line.trim();
            if stripped.is_empty() || stripped.starts_with('#') {
                continue;
            }
            patterns.push(stripped.to_string());
        }
    }
    PatternSet::new(&patterns)
}

fn collect_directory(
    directory: &Path,
    root: &Path,
    result: &mut Vec<PathBuf>,
    ignore: &PatternSet,
    config: &Config,
) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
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
            if !config.suppress_file_rules && ignore.ignores(&relative, true, None) {
                continue;
            }
            collect_directory(&path, root, result, ignore, config);
        } else {
            result.push(path);
        }
    }
}

fn expand(
    pattern: &str,
    root: &Path,
    result: &mut Vec<PathBuf>,
    ignore: &PatternSet,
    config: &Config,
) {
    let absolute = if pattern.starts_with('/') {
        PathBuf::from(pattern)
    } else {
        root.join(pattern)
    };
    if let Ok(metadata) = std::fs::symlink_metadata(&absolute) {
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            collect_directory(&absolute, root, result, ignore, config);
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

fn relative_path(full: &Path, root: &Path) -> String {
    let full_text = full.to_string_lossy();
    let mut base = root.to_string_lossy().into_owned();
    while base.len() > 1 && base.ends_with('/') {
        base.pop();
    }
    let prefix = format!("{base}/");
    if full_text.starts_with(&prefix) {
        full_text[prefix.len()..].to_string()
    } else {
        full_text.into_owned()
    }
}
