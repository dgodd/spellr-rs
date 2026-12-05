// End-to-end checks of the command line, run against the built binary.
// The integration test binary is told where it is by Cargo, so no crates are
// needed to exercise the real process.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!(
        "spellr-rs-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).expect("create the temporary directory");
    path
}

fn spellr(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_spellr"))
        .args(arguments)
        .current_dir(directory)
        .env_remove("SPELLR_LIB")
        .output()
        .expect("run the spellr binary")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn version_matches_the_package() {
    let directory = temp_dir("version");
    let output = spellr(&directory, &["--version"]);
    assert!(output.status.success());
    assert_eq!(stdout(&output), format!("{}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn help_lists_the_usage() {
    let directory = temp_dir("help");
    let output = spellr(&directory, &["--help"]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("Usage: spellr"));
}

#[test]
fn quiet_accepts_known_words() {
    let directory = temp_dir("clean");
    fs::write(
        directory.join("clean.txt"),
        "The quick brown fox jumps over the lazy dog.\n",
    )
    .expect("write the fixture");
    let output = spellr(&directory, &["--quiet", "clean.txt"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn a_misspelling_is_reported() {
    let directory = temp_dir("misspelling");
    fs::write(directory.join("typo.txt"), "teh mispelled wrod\n").expect("write the fixture");
    let output = spellr(&directory, &["typo.txt"]);
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(text.contains("teh"), "stdout: {text}");
    assert!(text.contains("mispelled"), "stdout: {text}");
}

#[test]
fn wordlist_mode_prints_normalized_words() {
    let directory = temp_dir("wordlist");
    fs::write(directory.join("typo.txt"), "Teh Mispelled\n").expect("write the fixture");
    let output = spellr(&directory, &["--wordlist", "typo.txt"]);
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(text.contains("teh"), "stdout: {text}");
    assert!(text.contains("mispelled"), "stdout: {text}");
}

#[test]
fn dry_run_lists_every_file() {
    let directory = temp_dir("dry-run");
    fs::write(directory.join("a.txt"), "hello\n").expect("write the fixture");
    fs::write(directory.join("b.txt"), "hello\n").expect("write the fixture");
    let output = spellr(&directory, &["--dry-run"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.contains("a.txt"), "stdout: {text}");
    assert!(text.contains("b.txt"), "stdout: {text}");
}

#[test]
fn autocorrect_rewrites_a_misspelling() {
    let directory = temp_dir("autocorrect");
    let file = directory.join("typo.txt");
    fs::write(&file, "wrod\n").expect("write the fixture");
    let output = spellr(&directory, &["--autocorrect", "typo.txt"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = fs::read_to_string(&file).expect("read the corrected file");
    assert_eq!(text.trim(), "word");
}

#[test]
fn disable_blocks_span_lines() {
    let directory = temp_dir("disable");
    fs::write(
        directory.join("a.txt"),
        "spellr:disable\nwrod\nspellr:enable\n",
    )
    .expect("write the fixture");
    let output = spellr(&directory, &["--quiet", "a.txt"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn reports_conflicting_language_keys() {
    let directory = temp_dir("cli-config-conflict");
    fs::write(
        directory.join(".spellr.yml"),
        "languages:\n  ruby: {}\n  russian: {}\n",
    )
    .expect("write the config");
    let output = spellr(&directory, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(stderr(&output).contains("ruby & russian share the same language key (r)"));
}

#[test]
fn reports_a_missing_config_file() {
    let directory = temp_dir("cli-config-missing");
    let output = spellr(&directory, &["--config", "missing.yml"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(stderr(&output).contains("not found or not readable"));
}

#[test]
fn interactive_and_parallel_conflict_in_either_order() {
    for arguments in [
        ["--interactive", "--parallel"],
        ["--parallel", "--interactive"],
    ] {
        let directory = temp_dir("cli-config-interactive");
        let output = spellr(&directory, &arguments);
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains("--interactive is incompatible with --parallel"));
    }
}

#[test]
fn parallel_and_serial_report_the_same_errors() {
    let directory = temp_dir("parallel");
    for index in 0..70 {
        fs::write(directory.join(format!("f{index}.txt")), "teh wrod\n")
            .expect("write the fixture");
    }
    let parallel = spellr(&directory, &[]);
    let serial = spellr(&directory, &["--no-parallel"]);
    assert_eq!(parallel.status.code(), serial.status.code());
    assert_eq!(stdout(&parallel), stdout(&serial));
}

#[test]
fn autocorrect_leaves_an_unfixable_word_alone() {
    let directory = temp_dir("cli-autocorrect-unfixable");
    let file = directory.join("typo.txt");
    fs::write(&file, "qwzxqwzx\n").expect("write the fixture");
    let output = spellr(&directory, &["--autocorrect", "typo.txt"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(fs::read_to_string(&file).unwrap(), "qwzxqwzx\n");
    assert!(stdout(&output).contains("qwzxqwzx"));
}

#[test]
fn skips_invalid_utf8_files() {
    let directory = temp_dir("cli-invalid-utf8");
    fs::write(directory.join("invalid.txt"), [0xff, 0xfe, 0x00]).expect("write the fixture");
    fs::write(directory.join("typo.txt"), "wrod\n").expect("write the fixture");
    let output = spellr(&directory, &["--wordlist"]);
    assert_eq!(output.status.code(), Some(1));
    let errors = stderr(&output);
    assert!(
        errors.contains("Skipped unreadable file:"),
        "stderr: {errors}"
    );
    assert!(errors.contains("invalid.txt"), "stderr: {errors}");
    assert!(stdout(&output).contains("wrod"));
}

#[cfg(unix)]
#[test]
fn skips_symlinks_to_directories_and_missing_targets() {
    let directory = temp_dir("cli-symlinks");
    fs::create_dir(directory.join("target")).expect("create the target");
    std::os::unix::fs::symlink(directory.join("target"), directory.join("dir-link"))
        .expect("link a directory");
    std::os::unix::fs::symlink(directory.join("missing"), directory.join("dead-link"))
        .expect("link a missing path");
    fs::write(directory.join("typo.txt"), "wrod\n").expect("write the fixture");
    let output = spellr(&directory, &["--wordlist"]);
    assert_eq!(output.status.code(), Some(1));
    let errors = stderr(&output);
    assert!(errors.contains("dir-link"), "stderr: {errors}");
    assert!(errors.contains("dead-link"), "stderr: {errors}");
}

#[test]
fn version_flags_and_extra_arguments() {
    let directory = temp_dir("cli-version-flags");
    let expected = format!("{}\n", env!("CARGO_PKG_VERSION"));
    for arguments in [
        &["-v"][..],
        &["-vi"][..],
        &["-v", "--version"][..],
        &["--version", "--interactive"][..],
    ] {
        let output = spellr(&directory, arguments);
        assert!(output.status.success(), "{arguments:?}");
        assert_eq!(stdout(&output), expected, "{arguments:?}");
    }
}

#[test]
fn double_dash_treats_the_rest_as_files() {
    let directory = temp_dir("cli-double-dash");
    fs::write(directory.join("--quiet"), "wrod\n").expect("write the fixture");
    let output = spellr(&directory, &["--", "--quiet"]);
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(text.contains("--quiet"), "stdout: {text}");
    assert!(text.contains("wrod"), "stdout: {text}");
}

#[test]
fn config_can_be_given_in_several_forms() {
    let directory = temp_dir("cli-config-forms");
    fs::write(directory.join(".spellr.yml"), "word_minimum_length: 2\n").expect("write the config");
    fs::write(directory.join("words.txt"), "qx zq\n").expect("write the fixture");
    for arguments in [
        &["-c", ".spellr.yml", "words.txt"][..],
        &["-c.spellr.yml", "words.txt"][..],
        &["--config=.spellr.yml", "words.txt"][..],
    ] {
        let output = spellr(&directory, arguments);
        assert_eq!(output.status.code(), Some(1), "{arguments:?}");
        assert!(stdout(&output).contains("qx"), "{arguments:?}");
    }
}

#[test]
fn rejects_unknown_options_and_a_missing_config_argument() {
    let directory = temp_dir("cli-option-errors");
    let unknown = spellr(&directory, &["--nope"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(stdout(&unknown).is_empty());
    assert!(stderr(&unknown).contains("invalid option: --nope"));

    let missing = spellr(&directory, &["-c"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).contains("missing argument: -c"));
}

#[test]
fn wordlist_parallel_and_serial_agree() {
    let directory = temp_dir("cli-wordlist-parallel");
    for index in 0..70 {
        fs::write(directory.join(format!("f{index}.txt")), "wrod\n").expect("write the fixture");
    }
    let parallel = spellr(&directory, &["--wordlist"]);
    let serial = spellr(&directory, &["--wordlist", "--no-parallel"]);
    assert_eq!(parallel.status.code(), serial.status.code());
    assert_eq!(stdout(&parallel), stdout(&serial));
}

#[test]
fn version_matches_the_changelog() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let changelog = fs::read_to_string(manifest.join("CHANGELOG.md")).expect("read the changelog");
    let header = changelog
        .lines()
        .find(|line| line.starts_with("# v"))
        .expect("a version header");
    let expected = header.trim_start_matches("# v");
    assert_eq!(expected, env!("CARGO_PKG_VERSION"));
    let output = spellr(&temp_dir("cli-version-changelog"), &["--version"]);
    assert_eq!(stdout(&output), format!("{expected}\n"));
}

#[test]
fn languages_apply_by_extension_and_hashbang() {
    let directory = temp_dir("cli-languages");
    let body = "\"string\".casecmp \"STRING\"\n";
    fs::write(directory.join("test.rb"), body).expect("write the fixture");
    fs::write(
        directory.join("test_env_ruby"),
        format!("#!/usr/bin/env ruby\n{body}"),
    )
    .expect("write the fixture");
    fs::write(
        directory.join("test_bin_ruby"),
        format!("#!/bin/ruby\n{body}"),
    )
    .expect("write the fixture");
    fs::write(directory.join("test_control.txt"), body).expect("write the fixture");
    fs::write(directory.join("test_control_no_ext"), body).expect("write the fixture");
    fs::write(directory.join("empty_no_ext"), "").expect("write the fixture");

    let output = spellr(&directory, &[]);
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    for ruby_file in ["test.rb", "test_env_ruby", "test_bin_ruby"] {
        assert!(!text.contains(&format!("{ruby_file}:")), "stdout: {text}");
    }
    for text_file in ["test_control.txt", "test_control_no_ext"] {
        assert!(text.contains(&format!("{text_file}:")), "stdout: {text}");
    }
    let errors = stderr(&output);
    assert!(errors.contains("6 files checked"), "stderr: {errors}");
    assert!(errors.contains("2 errors found"), "stderr: {errors}");
}
