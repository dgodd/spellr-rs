// Run the tokenizer over the files and hand each unmatched token to the
// reporter, serially or across a small worker pool.

use crate::config::Config;
use crate::file::File;
use crate::key_tuner::NaiveBayes;
use crate::report::{aqua, build, FileReport, Reporter, ReporterKind};
use crate::tokenizer::{line_disabled, LineTokenizer, Restart, Token};
use std::borrow::Cow;
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

const MAX_WORKERS: usize = 4;
const MIN_PARALLEL_FILES: usize = 64;

pub fn run(
    files: &Arc<Vec<File>>,
    config: &Arc<Config>,
    reporter: &mut Box<dyn Reporter>,
    kind: ReporterKind,
) {
    let bayes = Arc::new(NaiveBayes::load(
        &config.library,
        config.key_heuristic_weight,
    ));
    let workers = if config.parallel && files.len() >= MIN_PARALLEL_FILES {
        worker_count(files.len())
    } else {
        1
    };
    if workers > 1 {
        run_parallel(files, config, &bayes, reporter, kind, workers);
    } else {
        for file in files.iter() {
            check_one(file, config, &bayes, reporter);
        }
    }
    reporter.finish();
}

fn worker_count(files: usize) -> usize {
    let available = thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1);
    available.min(MAX_WORKERS).min(files)
}

fn run_parallel(
    files: &Arc<Vec<File>>,
    config: &Arc<Config>,
    bayes: &Arc<NaiveBayes>,
    reporter: &mut Box<dyn Reporter>,
    kind: ReporterKind,
    workers: usize,
) {
    let next = Arc::new(AtomicUsize::new(0));
    let (sender, receiver) = mpsc::channel::<Vec<(usize, FileReport)>>();
    let mut handles = Vec::new();

    for _ in 0..workers {
        let files = files.clone();
        let config = config.clone();
        let bayes = bayes.clone();
        let next = next.clone();
        let sender = sender.clone();
        handles.push(thread::spawn(move || {
            let mut reports = Vec::new();
            loop {
                let index = next.fetch_add(1, Ordering::SeqCst);
                if index >= files.len() {
                    break;
                }
                let mut worker_reporter = build(kind, config.clone());
                check_one(&files[index], &config, &bayes, &mut worker_reporter);
                reports.push((index, worker_reporter.export()));
            }
            let _ = sender.send(reports);
        }));
    }
    drop(sender);

    let mut collected: Vec<Option<FileReport>> = (0..files.len()).map(|_| None).collect();
    for batch in receiver {
        for (index, report) in batch {
            collected[index] = Some(report);
        }
    }
    for handle in handles {
        let _ = handle.join();
    }
    for report in collected.into_iter().flatten() {
        reporter.merge(report);
    }
}

fn check_one(file: &File, config: &Config, bayes: &NaiveBayes, reporter: &mut Box<dyn Reporter>) {
    match file_content(file) {
        None => {
            let message = format!("Skipped unreadable file: {}", aqua(&file.relative_path()));
            reporter.data_mut().warn(&message);
        }
        Some(content) => {
            check_file_with(file, &content, config, bayes, reporter);
            reporter.data_mut().counts.checked += 1;
        }
    }
}

fn check_file_with(
    file: &File,
    content: &str,
    config: &Config,
    bayes: &NaiveBayes,
    reporter: &mut Box<dyn Reporter>,
) {
    let mut start: Option<Restart> = None;
    loop {
        let restart = tokenize_with(file, start, content, config, bayes, reporter);
        match restart {
            None => break,
            Some(next) => start = Some(next),
        }
    }
}

fn tokenize_with(
    file: &File,
    start_at: Option<Restart>,
    content: &str,
    config: &Config,
    bayes: &NaiveBayes,
    reporter: &mut Box<dyn Reporter>,
) -> Option<Restart> {
    let wordlists = config.wordlists_for(file);
    let text: Cow<'_, str> = match start_at {
        None => Cow::Borrowed(content),
        Some(_) => Cow::Owned(file.read().unwrap_or_default()),
    };
    let start_line = start_at.map(|start| start.line_number).unwrap_or(1);
    let disabled = Cell::new(false);

    let mut line_start = 0usize;
    let mut line_number = 1usize;
    while line_start < text.len() {
        let line_end = match text.as_bytes()[line_start..]
            .iter()
            .position(|byte| *byte == b'\n')
        {
            Some(offset) => line_start + offset + 1,
            None => text.len(),
        };
        let line_text = &text[line_start..line_end];
        if line_number >= start_line && !line_disabled(line_text) {
            let mut tokenizer = LineTokenizer::new(line_text, config, bayes, true, &disabled);
            while !tokenizer.eos() {
                let Some(range) = tokenizer.next_term_range() else {
                    continue;
                };
                if tokenizer.disabled() {
                    continue;
                }
                let term = &line_text[range.start..range.end];
                if tokenizer.known_in(term, &wordlists) {
                    continue;
                }
                let byte_start = range.start;
                let char_start = line_text
                    .get(..byte_start)
                    .map(|prefix| prefix.chars().count())
                    .unwrap_or(0);
                let token = Token {
                    text: term.to_string(),
                    line_text: line_text.to_string(),
                    line_number,
                    char_offset: char_start,
                    byte_offset: byte_start,
                    absolute_byte_offset: line_start + byte_start,
                    file: Arc::new(File::new(
                        file.path().to_path_buf(),
                        file.pwd().to_path_buf(),
                    )),
                };
                match reporter.call(&token) {
                    Some(restart_token) => return Some(restart_token.restart()),
                    None => reporter.data_mut().exit_code = 1,
                }
            }
        }
        line_start = line_end;
        line_number += 1;
    }
    None
}

fn file_content(file: &File) -> Option<String> {
    let metadata = std::fs::metadata(file.path()).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let bytes = std::fs::read(file.path()).ok()?;
    String::from_utf8(bytes).ok()
}
