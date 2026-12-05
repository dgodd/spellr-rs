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
