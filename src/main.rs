mod check;
mod cli;
mod config;
mod embedded;
mod file;
mod file_list;
mod fx_hash;
mod gitignore;
mod key_tuner;
mod normalize;
mod paths;
mod pattern;
mod report;
mod suggest;
mod term;
#[cfg(test)]
mod test_support;
mod token;
mod tokenizer;
mod url;
mod wordlist;
mod yaml;

use std::env;
use std::path::PathBuf;

fn main() {
    let pwd: PathBuf = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let args: Vec<String> = env::args().skip(1).collect();
    let status = cli::run(&args, pwd);
    std::process::exit(status);
}
