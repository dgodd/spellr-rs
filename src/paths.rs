// Where data comes from: the copies in the binary, or an external tree when
// SPELLR_LIB names one.

use crate::embedded;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub enum Library {
    Embedded,
    Disk(PathBuf),
}

impl Library {
    pub fn from_env() -> Library {
        match std::env::var_os("SPELLR_LIB") {
            Some(path) => Library::Disk(PathBuf::from(path)),
            None => Library::Embedded,
        }
    }

    pub fn read(&self, relative: &str) -> Option<Cow<'static, [u8]>> {
        match self {
            Library::Embedded => embedded::embedded(relative).map(Cow::Borrowed),
            Library::Disk(root) => std::fs::read(root.join(relative)).ok().map(Cow::Owned),
        }
    }

    pub fn exists(&self, relative: &str) -> bool {
        match self {
            Library::Embedded => embedded::embedded(relative).is_some(),
            Library::Disk(root) => root.join(relative).is_file(),
        }
    }

    pub fn wordlist(&self, name: &str) -> String {
        format!("wordlists/{name}.txt")
    }

    pub fn locale_wordlist(&self, name: &str, locale: &str) -> String {
        format!("wordlists/{name}/{locale}.txt")
    }

    pub fn default_config(&self) -> String {
        "spellr/default_config.yml".to_string()
    }

    pub fn classifier_data(&self) -> String {
        "spellr/key_tuner/data.yml".to_string()
    }
}

pub fn resolve_config_path(pwd: &Path, path: &str) -> PathBuf {
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        pwd.join(candidate)
    }
}
