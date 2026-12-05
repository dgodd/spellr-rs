// Bundled data, copied verbatim into the binary. The iyi build embeds zstd
// blobs; the Rust build embeds the source files and saves a dependency.

pub fn embedded(name: &str) -> Option<&'static [u8]> {
    match name {
        "wordlists/css.txt" => Some(include_bytes!("../data/wordlists/css.txt")),
        "wordlists/dockerfile.txt" => Some(include_bytes!("../data/wordlists/dockerfile.txt")),
        "wordlists/english.txt" => Some(include_bytes!("../data/wordlists/english.txt")),
        "wordlists/html.txt" => Some(include_bytes!("../data/wordlists/html.txt")),
        "wordlists/javascript.txt" => Some(include_bytes!("../data/wordlists/javascript.txt")),
        "wordlists/ruby.txt" => Some(include_bytes!("../data/wordlists/ruby.txt")),
        "wordlists/shell.txt" => Some(include_bytes!("../data/wordlists/shell.txt")),
        "wordlists/spellr.txt" => Some(include_bytes!("../data/wordlists/spellr.txt")),
        "wordlists/english/AU.txt" => Some(include_bytes!("../data/wordlists/english/AU.txt")),
        "wordlists/english/CA.txt" => Some(include_bytes!("../data/wordlists/english/CA.txt")),
        "wordlists/english/GB.txt" => Some(include_bytes!("../data/wordlists/english/GB.txt")),
        "wordlists/english/GBs.txt" => Some(include_bytes!("../data/wordlists/english/GBs.txt")),
        "wordlists/english/GBz.txt" => Some(include_bytes!("../data/wordlists/english/GBz.txt")),
        "wordlists/english/US.txt" => Some(include_bytes!("../data/wordlists/english/US.txt")),
        "spellr/default_config.yml" => Some(include_bytes!("../data/spellr/default_config.yml")),
        "spellr/key_tuner/data.yml" => Some(include_bytes!("../data/spellr/key_tuner/data.yml")),
        _ => None,
    }
}
