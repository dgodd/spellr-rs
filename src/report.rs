// Output, counters and the reporters: normal, wordlist, quiet, autocorrect
// and interactive.

use crate::config::Config;
use crate::suggest::suggestions;
use crate::token::{Restart, Token};
use crate::wordlist::Wordlist;
use std::collections::{BTreeSet, HashSet, VecDeque};
use std::io::Write;
use std::sync::Arc;

const RED: &str = "\x1b[1;31m";
const GREEN: &str = "\x1b[1;32m";
const AQUA: &str = "\x1b[36m";
const BOLD: &str = "\x1b[1;39m";
const LIGHT: &str = "\x1b[2;39m";
const RESET: &str = "\x1b[0m";

#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub checked: i32,
    pub total: i32,
    pub total_fixed: i32,
    pub total_unfixed: i32,
    pub total_skipped: i32,
    pub total_added: i32,
}

#[derive(Debug)]
pub struct FileReport {
    pub stdout: String,
    pub stderr: String,
    pub counts: Counts,
    pub exit_code: i32,
    pub filenames: String,
    pub words: String,
}

pub struct ReportData {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub counts: Counts,
    pub exit_code: i32,
    pub filenames: BTreeSet<String>,
    pub words: BTreeSet<String>,
    pub live: bool,
}

impl ReportData {
    pub fn new() -> ReportData {
        ReportData {
            stdout: Vec::new(),
            stderr: Vec::new(),
            counts: Counts::default(),
            exit_code: 0,
            filenames: BTreeSet::new(),
            words: BTreeSet::new(),
            live: false,
        }
    }

    pub fn live() -> ReportData {
        let mut data = ReportData::new();
        data.live = true;
        data
    }

    pub fn puts(&mut self, text: &str) {
        if self.live {
            let mut bytes = text.as_bytes().to_vec();
            bytes.push(b'\n');
            write_stdout(&bytes);
            return;
        }
        self.stdout.extend_from_slice(text.as_bytes());
        self.stdout.push(b'\n');
    }

    pub fn print(&mut self, text: &str) {
        if self.live {
            write_stdout(text.as_bytes());
            return;
        }
        self.stdout.extend_from_slice(text.as_bytes());
    }

    pub fn warn(&mut self, text: &str) {
        if self.live {
            let mut bytes = text.as_bytes().to_vec();
            if !text.ends_with('\n') {
                bytes.push(b'\n');
            }
            write_stderr(&bytes);
            return;
        }
        self.stderr.extend_from_slice(text.as_bytes());
        if !text.ends_with('\n') {
            self.stderr.push(b'\n');
        }
    }

    pub fn print_value(&mut self, value: i32, noun: &str, verb: &str, hide_zero: bool) {
        if !hide_zero || value > 0 {
            self.warn(&format!("{} {}", pluralize(noun, value), verb));
        }
    }
}

pub fn export_data(data: &mut ReportData) -> FileReport {
    FileReport {
        stdout: take_string(&mut data.stdout),
        stderr: take_string(&mut data.stderr),
        counts: data.counts,
        exit_code: data.exit_code,
        filenames: data
            .filenames
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
        words: data
            .words
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn take_string(bytes: &mut Vec<u8>) -> String {
    String::from_utf8(std::mem::take(bytes))
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

pub trait Reporter {
    fn call(&mut self, token: &Token) -> Option<Restart>;
    /// Called once per file before its tokens are checked, so reporters that
    /// need the file's wordlists do not recompute them for every token.
    fn begin_file(&mut self, _wordlists: &[Arc<Wordlist>]) {}
    fn finish(&mut self);
    fn merge(&mut self, report: FileReport);
    fn export(&mut self) -> FileReport;
    fn data_mut(&mut self) -> &mut ReportData;
    fn flush(&mut self);
}

fn merge_common(data: &mut ReportData, report: &FileReport) {
    data.stderr.extend_from_slice(report.stderr.as_bytes());
    data.stdout.extend_from_slice(report.stdout.as_bytes());
    data.counts.checked += report.counts.checked;
    data.counts.total += report.counts.total;
    data.counts.total_fixed += report.counts.total_fixed;
    data.counts.total_unfixed += report.counts.total_unfixed;
    data.counts.total_skipped += report.counts.total_skipped;
    data.counts.total_added += report.counts.total_added;
    if report.exit_code != 0 {
        data.exit_code = 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReporterKind {
    Normal,
    Wordlist,
    Quiet,
    Interactive,
    Autocorrect,
}

pub fn build(kind: ReporterKind, config: Arc<Config>) -> Box<dyn Reporter> {
    match kind {
        ReporterKind::Normal => Box::new(NormalReporter::new()),
        ReporterKind::Wordlist => Box::new(WordlistReporter::new()),
        ReporterKind::Quiet => Box::new(QuietReporter::new()),
        ReporterKind::Autocorrect => Box::new(AutocorrectReporter::new()),
        ReporterKind::Interactive => Box::new(InteractiveReporter::new(config)),
    }
}

// --- normal ---

pub struct NormalReporter {
    data: ReportData,
}

impl NormalReporter {
    pub fn new() -> NormalReporter {
        NormalReporter {
            data: ReportData::new(),
        }
    }
}

impl Reporter for NormalReporter {
    fn call(&mut self, token: &Token) -> Option<Restart> {
        let line = format!(
            "{} {}",
            aqua(&token.location_text()),
            token.highlight().trim()
        );
        self.data.puts(&line);
        self.data.counts.total += 1;
        self.data
            .filenames
            .insert(token.file.relative_path().to_string());
        None
    }

    fn finish(&mut self) {
        self.data.warn("");
        let checked = self.data.counts.checked;
        let total = self.data.counts.total;
        self.data.print_value(checked, "file", "checked", false);
        self.data.print_value(total, "error", "found", false);
        if total > 0 {
            self.data
                .warn("\nto add or replace words interactively, run:");
            let mut command = "spellr --interactive".to_string();
            if self.data.filenames.len() <= 20 {
                command.push(' ');
                command.push_str(
                    &self
                        .data
                        .filenames
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
            self.data.warn(&format!("  {command}"));
        }
    }

    fn merge(&mut self, report: FileReport) {
        for name in report.filenames.split('\n').filter(|name| !name.is_empty()) {
            self.data.filenames.insert(name.to_string());
        }
        merge_common(&mut self.data, &report);
    }

    fn data_mut(&mut self) -> &mut ReportData {
        &mut self.data
    }

    fn flush(&mut self) {
        write_stdout(&self.data.stdout);
        write_stderr(&self.data.stderr);
    }

    fn export(&mut self) -> FileReport {
        export_data(&mut self.data)
    }
}

// --- wordlist ---

pub struct WordlistReporter {
    data: ReportData,
}

impl WordlistReporter {
    pub fn new() -> WordlistReporter {
        WordlistReporter {
            data: ReportData::new(),
        }
    }
}

impl Reporter for WordlistReporter {
    fn call(&mut self, token: &Token) -> Option<Restart> {
        self.data.words.insert(token.normalized());
        None
    }

    fn finish(&mut self) {
        if self.data.words.is_empty() {
            return;
        }
        let joined = self
            .data
            .words
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        self.data.puts(&joined);
    }

    fn merge(&mut self, report: FileReport) {
        for word in report.words.split('\n').filter(|word| !word.is_empty()) {
            self.data.words.insert(word.to_string());
        }
        merge_common(&mut self.data, &report);
    }

    fn data_mut(&mut self) -> &mut ReportData {
        &mut self.data
    }

    fn flush(&mut self) {
        write_stdout(&self.data.stdout);
        write_stderr(&self.data.stderr);
    }

    fn export(&mut self) -> FileReport {
        export_data(&mut self.data)
    }
}

// --- quiet ---

pub struct QuietReporter {
    data: ReportData,
}

impl QuietReporter {
    pub fn new() -> QuietReporter {
        QuietReporter {
            data: ReportData::new(),
        }
    }
}

impl Reporter for QuietReporter {
    fn call(&mut self, _token: &Token) -> Option<Restart> {
        None
    }

    fn finish(&mut self) {}

    fn merge(&mut self, report: FileReport) {
        merge_common(&mut self.data, &report);
    }

    fn data_mut(&mut self) -> &mut ReportData {
        &mut self.data
    }

    fn flush(&mut self) {
        write_stdout(&self.data.stdout);
        write_stderr(&self.data.stderr);
    }

    fn export(&mut self) -> FileReport {
        export_data(&mut self.data)
    }
}

// --- autocorrect ---

pub struct AutocorrectReporter {
    data: ReportData,
    wordlists: Vec<Arc<Wordlist>>,
}

impl AutocorrectReporter {
    pub fn new() -> AutocorrectReporter {
        AutocorrectReporter {
            data: ReportData::new(),
            wordlists: Vec::new(),
        }
    }
}

impl Reporter for AutocorrectReporter {
    fn call(&mut self, token: &Token) -> Option<Restart> {
        let line = format!(
            "{} {}",
            aqua(&token.location_text()),
            token.highlight().trim()
        );
        self.data.puts(&line);
        let replacement = suggestions(token, &self.wordlists, 1).into_iter().next();
        let Some(replacement) = replacement else {
            self.data.counts.total_unfixed += 1;
            return None;
        };
        token.replace(&replacement);
        self.data.counts.total_fixed += 1;
        let line = format!("Replaced {} with {}", red(token.text), green(&replacement));
        self.data.puts(&line);
        Some(token.restart())
    }

    fn begin_file(&mut self, wordlists: &[Arc<Wordlist>]) {
        self.wordlists = wordlists.to_vec();
    }

    fn finish(&mut self) {
        self.data.warn("");
        let checked = self.data.counts.checked;
        let fixed = self.data.counts.total_fixed;
        let unfixed = self.data.counts.total_unfixed;
        self.data.print_value(checked, "file", "checked", false);
        self.data
            .print_value(fixed + unfixed, "error", "found", false);
        self.data.print_value(fixed, "error", "fixed", true);
        self.data.print_value(unfixed, "error", "unfixed", true);
    }

    fn merge(&mut self, report: FileReport) {
        merge_common(&mut self.data, &report);
    }

    fn data_mut(&mut self) -> &mut ReportData {
        &mut self.data
    }

    fn flush(&mut self) {
        write_stdout(&self.data.stdout);
        write_stderr(&self.data.stderr);
    }

    fn export(&mut self) -> FileReport {
        export_data(&mut self.data)
    }
}

// --- interactive ---

pub struct InteractiveReporter {
    data: ReportData,
    config: Arc<Config>,
    wordlists: Vec<Arc<Wordlist>>,
    scripted_answers: Option<VecDeque<String>>,
    global_skips: HashSet<String>,
    global_replacements: std::collections::HashMap<String, String>,
    stopped: bool,
}

impl InteractiveReporter {
    pub fn new(config: Arc<Config>) -> InteractiveReporter {
        InteractiveReporter {
            data: ReportData::live(),
            config,
            wordlists: Vec::new(),
            scripted_answers: None,
            global_skips: HashSet::new(),
            global_replacements: std::collections::HashMap::new(),
            stopped: false,
        }
    }

    #[cfg(test)]
    fn scripted(config: Arc<Config>, answers: Vec<String>) -> InteractiveReporter {
        InteractiveReporter {
            data: ReportData::new(),
            config,
            wordlists: Vec::new(),
            scripted_answers: Some(answers.into_iter().collect()),
            global_skips: HashSet::new(),
            global_replacements: std::collections::HashMap::new(),
            stopped: false,
        }
    }

    fn read_answer(&mut self) -> Option<String> {
        if let Some(answers) = &mut self.scripted_answers {
            return answers.pop_front();
        }
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => Some(line.trim_end_matches(['\n', '\r']).to_string()),
            Err(_) => None,
        }
    }

    fn number_suggestions(&self, suggested: &[String]) -> String {
        let mut parts = Vec::new();
        for (index, word) in suggested.iter().enumerate() {
            parts.push(format!("{} {}", key(&(index + 1).to_string()), word));
        }
        parts.join(", ")
    }

    fn prompt(&mut self, token: &Token, suggested: &[String]) -> Option<Restart> {
        loop {
            self.data
                .print("[a]dd, [r]eplace, [s]kip, [h]elp, [^C] to exit: ");
            let Some(answer) = self.read_answer() else {
                self.stopped = true;
                return None;
            };
            let choice = answer.trim();
            if let Some(number) = as_suggestion(choice, suggested) {
                let replacement = suggested[number - 1].clone();
                self.replace_token(token, &replacement, false);
                return Some(token.restart());
            }
            match choice {
                "a" | "A" => {
                    if self.add_to_wordlist(token) {
                        return Some(token.restart());
                    }
                    return None;
                }
                "s" => return self.skip(token),
                "S" => {
                    self.global_skips.insert(token.text.to_string());
                    return self.skip(token);
                }
                "r" | "R" => {
                    let global = choice == "R";
                    return self.prompt_replacement(token, global);
                }
                "h" | "?" => self.print_help(),
                "q" => std::process::exit(1),
                _ => self.data.print("\u{7}"),
            }
        }
    }

    fn prompt_replacement(&mut self, token: &Token, global: bool) -> Option<Restart> {
        self.data.puts("");
        self.data.puts(&format!("  {}", lighten("[^C] to go back")));
        loop {
            self.data.print(&format!(
                "  Replace {}{} with: ",
                if global { "all " } else { "" },
                red(token.text)
            ));
            let Some(answer) = self.read_answer() else {
                self.stopped = true;
                return None;
            };
            let replacement = answer.trim();
            if replacement.is_empty() || replacement == token.text {
                self.data.print("\u{7}");
                continue;
            }
            if global {
                self.global_replacements
                    .insert(token.text.to_string(), replacement.to_string());
            }
            self.replace_token(token, replacement, global);
            return Some(token.restart());
        }
    }

    fn replace_token(&mut self, token: &Token, replacement: &str, global: bool) {
        token.replace(replacement);
        self.data.counts.total_fixed += 1;
        self.data.puts(&format!(
            "Replaced {}{} with {}",
            if global { "all " } else { "" },
            red(token.text),
            green(replacement)
        ));
    }

    fn skip(&mut self, token: &Token) -> Option<Restart> {
        self.data.counts.total_skipped += 1;
        self.data.puts(&format!("Skipped {}", red(token.text)));
        None
    }

    fn add_to_wordlist(&mut self, token: &Token) -> bool {
        let addable: Vec<(String, String, Arc<crate::wordlist::Wordlist>)> = self
            .config
            .languages_for(&token.file)
            .into_iter()
            .filter(|language| language.addable())
            .map(|language| {
                (
                    language.key.clone(),
                    language.name.clone(),
                    language.project_wordlist().clone(),
                )
            })
            .collect();
        if addable.is_empty() {
            self.data
                .puts(&format!("No wordlist can take {}", red(token.text)));
            return false;
        }
        let mut chosen = 0usize;
        if addable.len() > 1 {
            for (key, name, _) in &addable {
                self.data.puts(&format!("  {} {}", key_label(key), name));
            }
            self.data.puts(&format!("  [^{}] to go back", bold("C")));
            self.data
                .print(&format!("  Add {} to which wordlist? ", red(token.text)));
            let Some(answer) = self.read_answer() else {
                return false;
            };
            let answer = answer.trim();
            let Some(found) = addable.iter().position(|(key, _, _)| key == answer) else {
                return false;
            };
            chosen = found;
        }
        let (_, name, wordlist) = &addable[chosen];
        if let Err(error) = wordlist.add_word(token.text) {
            self.data
                .warn(&format!("Could not write the wordlist: {error}"));
            return false;
        }
        self.data.counts.total_added += 1;
        let line = format!("\nAdded {} to the {} wordlist", red(token.text), bold(name));
        self.data.puts(&line);
        true
    }

    fn print_help(&mut self) {
        self.data.puts("");
        self.data.puts(&format!(
            "{} Replace the word with the numbered suggestion",
            key("1")
        ));
        self.data
            .puts(&format!("{} Add the word to a word list", key("a")));
        self.data.puts(&format!("{} Replace the word", key("r")));
        self.data.puts(&format!(
            "{} Replace this and all future instances",
            key("R")
        ));
        self.data.puts(&format!("{} Skip the word", key("s")));
        self.data
            .puts(&format!("{} Skip this and all future instances", key("S")));
        self.data.puts(&format!("{} Show this help", key("h")));
        self.data
            .puts(&format!("[ctrl] + {} Exit spellr", key("C")));
        self.data.puts("");
    }
}

impl Reporter for InteractiveReporter {
    fn call(&mut self, token: &Token) -> Option<Restart> {
        if self.stopped {
            return None;
        }
        if let Some(replacement) = self.global_replacements.get(token.text).cloned() {
            token.replace(&replacement);
            self.data.counts.total_fixed += 1;
            let line = format!(
                "Automatically replaced {} with {}",
                red(token.text),
                green(&replacement)
            );
            self.data.puts(&line);
            return Some(token.restart());
        }
        if self.global_skips.contains(token.text) {
            self.data
                .puts(&format!("Automatically skipped {}", red(token.text)));
            self.data.counts.total_skipped += 1;
            return None;
        }

        let line = format!(
            "{} {}",
            aqua(&token.location_text()),
            token.highlight().trim()
        );
        self.data.puts(&line);
        let suggested = suggestions(token, &self.wordlists, 5);
        if !suggested.is_empty() {
            self.data.puts(&format!(
                "Did you mean: {}",
                self.number_suggestions(&suggested)
            ));
        }
        self.prompt(token, &suggested)
    }

    fn begin_file(&mut self, wordlists: &[Arc<Wordlist>]) {
        self.wordlists = wordlists.to_vec();
    }

    fn finish(&mut self) {
        self.data.warn("");
        let checked = self.data.counts.checked;
        let total = self.data.counts.total_skipped
            + self.data.counts.total_fixed
            + self.data.counts.total_added;
        let skipped = self.data.counts.total_skipped;
        let fixed = self.data.counts.total_fixed;
        let added = self.data.counts.total_added;
        self.data.print_value(checked, "file", "checked", false);
        self.data.print_value(total, "error", "found", false);
        self.data.print_value(skipped, "error", "skipped", true);
        self.data.print_value(fixed, "error", "fixed", true);
        self.data.print_value(added, "word", "added", true);
    }

    fn merge(&mut self, report: FileReport) {
        merge_common(&mut self.data, &report);
    }

    fn data_mut(&mut self) -> &mut ReportData {
        &mut self.data
    }

    fn flush(&mut self) {
        write_stdout(&self.data.stdout);
        write_stderr(&self.data.stderr);
    }

    fn export(&mut self) -> FileReport {
        export_data(&mut self.data)
    }
}

fn key_label(label: &str) -> String {
    key(label)
}

fn as_suggestion(choice: &str, suggested: &[String]) -> Option<usize> {
    if choice.is_empty() || !choice.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let number: usize = choice.parse().ok()?;
    if number < 1 || number > suggested.len() {
        return None;
    }
    Some(number)
}

fn pluralize(word: &str, count: i32) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

pub fn red(text: &str) -> String {
    format!("{RED}{text}{RESET}")
}

pub fn green(text: &str) -> String {
    format!("{GREEN}{text}{RESET}")
}

pub fn aqua(text: &str) -> String {
    format!("{AQUA}{text}{RESET}")
}

pub fn bold(text: &str) -> String {
    format!("{BOLD}{text}{RESET}")
}

pub fn lighten(text: &str) -> String {
    format!("{LIGHT}{text}{RESET}")
}

pub fn key(label: &str) -> String {
    let mut chars = label.chars();
    match chars.next() {
        None => format!("[{}]", bold(label)),
        Some(first) => {
            let rest: String = chars.collect();
            if rest.is_empty() {
                format!("[{}]", bold(label))
            } else {
                format!("[{}]{}", bold(&first.to_string()), rest)
            }
        }
    }
}

pub fn write_stdout(bytes: &[u8]) {
    let mut handle = std::io::stdout().lock();
    let _ = handle.write_all(bytes);
    let _ = handle.flush();
}

pub fn write_stderr(bytes: &[u8]) {
    let mut handle = std::io::stderr().lock();
    let _ = handle.write_all(bytes);
    let _ = handle.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(exit_code: i32, counts: Counts) -> FileReport {
        FileReport {
            stdout: String::new(),
            stderr: String::new(),
            counts,
            exit_code,
            filenames: String::new(),
            words: String::new(),
        }
    }

    #[test]
    fn exit_code_only_worsens() {
        let mut data = ReportData::new();
        merge_common(&mut data, &report(1, Counts::default()));
        assert_eq!(data.exit_code, 1);
        merge_common(&mut data, &report(0, Counts::default()));
        assert_eq!(data.exit_code, 1);
    }

    #[test]
    fn merging_adds_counts_and_output() {
        let mut data = ReportData::new();
        let first = FileReport {
            stdout: "one\n".to_string(),
            stderr: "err\n".to_string(),
            counts: Counts {
                checked: 2,
                total: 3,
                total_fixed: 1,
                total_unfixed: 2,
                total_skipped: 4,
                total_added: 5,
            },
            exit_code: 0,
            filenames: String::new(),
            words: String::new(),
        };
        merge_common(&mut data, &first);
        merge_common(&mut data, &first);
        assert_eq!(std::str::from_utf8(&data.stdout).unwrap(), "one\none\n");
        assert_eq!(std::str::from_utf8(&data.stderr).unwrap(), "err\nerr\n");
        assert_eq!(data.counts.checked, 4);
        assert_eq!(data.counts.total, 6);
        assert_eq!(data.counts.total_fixed, 2);
        assert_eq!(data.counts.total_unfixed, 4);
        assert_eq!(data.counts.total_skipped, 8);
        assert_eq!(data.counts.total_added, 10);
    }

    #[test]
    fn export_moves_the_output_buffers() {
        let mut data = ReportData::new();
        data.puts("hello");
        let exported = export_data(&mut data);
        assert_eq!(exported.stdout, "hello\n");
        assert!(data.stdout.is_empty());
    }

    fn interactive_setup(name: &str, body: &str) -> (std::path::PathBuf, Arc<crate::file::File>) {
        let dir = crate::test_support::temp_dir(name);
        let path = dir.join("typo.txt");
        std::fs::write(&path, body).expect("write the fixture");
        (dir.clone(), Arc::new(crate::file::File::new(path, dir)))
    }

    /// A token for the whole of `line`, which ends in a newline.
    fn interactive_token<'a>(file: &Arc<crate::file::File>, line: &'a str) -> Token<'a> {
        Token {
            text: line.trim_end_matches('\n'),
            line_text: line,
            line_number: 1,
            char_offset: 0,
            byte_offset: 0,
            absolute_byte_offset: 0,
            file: file.clone(),
        }
    }

    fn interactive_reporter(
        dir: &std::path::Path,
        file: &Arc<crate::file::File>,
        answers: &[&str],
    ) -> InteractiveReporter {
        let config = Arc::new(Config::new(dir.to_path_buf(), None));
        let mut reporter = InteractiveReporter::scripted(
            config.clone(),
            answers.iter().map(|answer| answer.to_string()).collect(),
        );
        reporter.begin_file(&config.wordlists_for(file));
        reporter
    }

    #[test]
    fn interactive_skip_leaves_the_file_alone() {
        let (dir, file) = interactive_setup("interactive-skip", "wrod\n");
        let mut reporter = interactive_reporter(&dir, &file, &["s"]);
        assert!(reporter.call(&interactive_token(&file, "wrod\n")).is_none());
        assert_eq!(reporter.data.counts.total_skipped, 1);
        assert_eq!(
            std::fs::read_to_string(dir.join("typo.txt")).unwrap(),
            "wrod\n"
        );
        assert!(String::from_utf8_lossy(&reporter.data.stdout).contains("Skipped"));
    }

    #[test]
    fn interactive_add_writes_the_project_wordlist() {
        let (dir, file) = interactive_setup("interactive-add", "wrod\n");
        let mut reporter = interactive_reporter(&dir, &file, &["a"]);
        assert!(reporter.call(&interactive_token(&file, "wrod\n")).is_some());
        assert_eq!(reporter.data.counts.total_added, 1);
        let wordlist = std::fs::read_to_string(dir.join(".spellr_wordlists/english.txt")).unwrap();
        assert!(wordlist.contains("wrod"));
    }

    #[test]
    fn interactive_replaces_with_a_suggestion() {
        let (dir, file) = interactive_setup("interactive-suggestion", "wrod\n");
        let mut reporter = interactive_reporter(&dir, &file, &["1"]);
        assert!(reporter.call(&interactive_token(&file, "wrod\n")).is_some());
        assert_eq!(reporter.data.counts.total_fixed, 1);
        assert_eq!(
            std::fs::read_to_string(dir.join("typo.txt")).unwrap(),
            "word\n"
        );
    }

    #[test]
    fn interactive_replaces_with_a_typed_word() {
        let (dir, file) = interactive_setup("interactive-replace", "wrod\n");
        let mut reporter = interactive_reporter(&dir, &file, &["r", "words"]);
        assert!(reporter.call(&interactive_token(&file, "wrod\n")).is_some());
        assert_eq!(reporter.data.counts.total_fixed, 1);
        assert_eq!(
            std::fs::read_to_string(dir.join("typo.txt")).unwrap(),
            "words\n"
        );
    }

    #[test]
    fn interactive_help_then_skip() {
        let (dir, file) = interactive_setup("interactive-help", "wrod\n");
        let mut reporter = interactive_reporter(&dir, &file, &["h", "s"]);
        assert!(reporter.call(&interactive_token(&file, "wrod\n")).is_none());
        assert_eq!(reporter.data.counts.total_skipped, 1);
        assert!(
            String::from_utf8_lossy(&reporter.data.stdout).contains("Add the word to a word list")
        );
    }

    #[test]
    fn interactive_global_skip_is_remembered() {
        let (dir, file) = interactive_setup("interactive-global-skip", "wrod\n");
        let mut reporter = interactive_reporter(&dir, &file, &["S"]);
        let token = interactive_token(&file, "wrod\n");
        assert!(reporter.call(&token).is_none());
        assert_eq!(reporter.data.counts.total_skipped, 1);
        assert!(reporter.call(&token).is_none());
        assert_eq!(reporter.data.counts.total_skipped, 2);
        assert!(String::from_utf8_lossy(&reporter.data.stdout).contains("Automatically skipped"));
    }

    #[test]
    fn interactive_eof_stops() {
        let (dir, file) = interactive_setup("interactive-eof", "wrod\n");
        let mut reporter = interactive_reporter(&dir, &file, &[]);
        let token = interactive_token(&file, "wrod\n");
        assert!(reporter.call(&token).is_none());
        assert!(reporter.stopped);
        assert!(reporter.call(&token).is_none());
    }
}
