// The command line: parse, validate, build the reporter, run.

use crate::check;
use crate::config::Config;
use crate::file_list;
use crate::paths::resolve_config_path;
use crate::report::{build, red, write_stderr, write_stdout, ReporterKind};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const VERSION: &str = "0.20.1";

const HELP_LINES: [&str; 14] = [
    "Usage: spellr [options] [files]",
    "",
    "    -w, --wordlist                   Outputs errors in wordlist format",
    "    -q, --quiet                      Silences output",
    "    -i, --interactive                Runs the spell check interactively",
    "    -a, --autocorrect                Autocorrect errors",
    "",
    "        --[no-]parallel              Run in parallel or not, default --parallel",
    "    -d, --dry-run                    List files to be checked",
    "    -f, --suppress-file-rules        Suppress all configured, default, and gitignore include and exclude patterns",
    "",
    "    -c, --config FILENAME            Path to the config file (default ./.spellr.yml)",
    "    -v, --version                    Returns the current version",
    "    -h, --help                       Shows this message",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Run,
    Version,
    Help,
    Error,
}

struct Options {
    reporter_kind: ReporterKind,
    action: Action,
    parallel: bool,
    dry_run: bool,
    suppress_file_rules: bool,
    config_file: Option<PathBuf>,
    files: Vec<String>,
    error_message: String,
    pending_config: bool,
}

impl Options {
    fn new() -> Options {
        Options {
            reporter_kind: ReporterKind::Normal,
            action: Action::Run,
            parallel: true,
            dry_run: false,
            suppress_file_rules: false,
            config_file: None,
            files: Vec::new(),
            error_message: String::new(),
            pending_config: false,
        }
    }
}

pub fn run(argv: &[String], pwd: PathBuf) -> i32 {
    let options = parse(argv, &pwd);
    match options.action {
        Action::Version => {
            write_stdout(format!("{VERSION}\n").as_bytes());
            return 0;
        }
        Action::Help => {
            write_stdout(format!("{}\n", HELP_LINES.join("\n")).as_bytes());
            return 0;
        }
        Action::Error => {
            write_stderr(format!("{}\n", red(&options.error_message)).as_bytes());
            return 1;
        }
        Action::Run => {}
    }

    let mut config = Config::new(pwd, options.config_file.clone());
    config.parallel = options.parallel;
    config.dry_run = options.dry_run;
    config.suppress_file_rules = options.suppress_file_rules;

    let interactive = options.reporter_kind == ReporterKind::Interactive;
    let errors = config.validation_errors(interactive, std::io::stdin().is_terminal());
    if !errors.is_empty() {
        write_stderr(format!("{}\n", red(&errors.join("\n"))).as_bytes());
        return 1;
    }

    let config = Arc::new(config);
    let files = Arc::new(file_list::list(&options.files, &config));

    if options.dry_run {
        let mut buffer = Vec::new();
        for file in files.iter() {
            buffer.extend_from_slice(file.relative_path().as_bytes());
            buffer.push(b'\n');
        }
        write_stdout(&buffer);
        return 0;
    }

    let mut reporter = build(options.reporter_kind, config.clone());
    check::run(&files, &config, &mut reporter, options.reporter_kind);
    reporter.flush();
    reporter.data_mut().exit_code
}

fn parse(argv: &[String], pwd: &Path) -> Options {
    let mut options = Options::new();
    let mut index = 0;
    while index < argv.len() {
        let argument = argv[index].as_str();

        if argument == "--" {
            index += 1;
            while index < argv.len() {
                options.files.push(argv[index].clone());
                index += 1;
            }
            break;
        } else if argument == "--wordlist" {
            options.reporter_kind = ReporterKind::Wordlist;
        } else if argument == "--quiet" {
            options.reporter_kind = ReporterKind::Quiet;
        } else if argument == "--interactive" {
            options.reporter_kind = ReporterKind::Interactive;
        } else if argument == "--autocorrect" {
            options.reporter_kind = ReporterKind::Autocorrect;
        } else if argument == "--parallel" {
            options.parallel = true;
        } else if argument == "--no-parallel" {
            options.parallel = false;
        } else if argument == "--dry-run" {
            options.dry_run = true;
        } else if argument == "--suppress-file-rules" {
            options.suppress_file_rules = true;
        } else if argument == "--version" {
            options.action = Action::Version;
            return options;
        } else if argument == "--help" {
            options.action = Action::Help;
            return options;
        } else if argument == "--config" {
            options.pending_config = true;
        } else if let Some(rest) = argument.strip_prefix("--config=") {
            handle_config(&mut options, rest, pwd);
            if options.action == Action::Error {
                return options;
            }
        } else if argument.starts_with("--") {
            fail(&mut options, &format!("invalid option: {argument}"));
            return options;
        } else if argument == "-c" {
            options.pending_config = true;
        } else if let Some(rest) = argument.strip_prefix("-c") {
            if !argument.starts_with("--") {
                handle_config(&mut options, rest, pwd);
                if options.action == Action::Error {
                    return options;
                }
            }
        } else if argument.starts_with('-') && argument.len() > 1 {
            if !parse_short(&mut options, argument, pwd) {
                return options;
            }
        } else {
            options.files.push(argument.to_string());
        }

        if options.pending_config {
            options.pending_config = false;
            index += 1;
            if index >= argv.len() {
                fail(&mut options, "missing argument: -c");
                return options;
            }
            handle_config(&mut options, &argv[index], pwd);
            if options.action == Action::Error {
                return options;
            }
        }

        index += 1;
    }
    options
}

fn parse_short(options: &mut Options, argument: &str, pwd: &Path) -> bool {
    let chars: Vec<char> = argument.chars().collect();
    let mut index = 1;
    while index < chars.len() {
        match chars[index] {
            'w' => options.reporter_kind = ReporterKind::Wordlist,
            'q' => options.reporter_kind = ReporterKind::Quiet,
            'i' => options.reporter_kind = ReporterKind::Interactive,
            'a' => options.reporter_kind = ReporterKind::Autocorrect,
            'd' => options.dry_run = true,
            'f' => options.suppress_file_rules = true,
            'v' => {
                options.action = Action::Version;
                return false;
            }
            'h' => {
                options.action = Action::Help;
                return false;
            }
            'c' => {
                let rest: String = chars[index + 1..].iter().collect();
                if rest.is_empty() {
                    options.pending_config = true;
                } else {
                    handle_config(options, &rest, pwd);
                    if options.action == Action::Error {
                        return false;
                    }
                }
                return true;
            }
            flag => {
                fail(options, &format!("invalid option: -{flag}"));
                return false;
            }
        }
        index += 1;
    }
    true
}

fn handle_config(options: &mut Options, path: &str, pwd: &Path) {
    let resolved = resolve_config_path(pwd, path);
    if !(resolved.is_file() && std::fs::File::open(&resolved).is_ok()) {
        options.action = Action::Error;
        options.error_message = format!(
            "Config error: {} not found or not readable",
            resolved.to_string_lossy()
        );
        return;
    }
    options.config_file = Some(resolved);
}

fn fail(options: &mut Options, message: &str) {
    options.action = Action::Error;
    options.error_message = message.to_string();
}
