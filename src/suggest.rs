// Did-you-mean suggestions: rank the dictionary by Jaro-Winkler similarity,
// then narrow by edit distance.

use crate::tokenizer::Token;
use crate::wordlist::Wordlist;
use std::collections::HashSet;
use std::sync::Arc;

const LONG_TERM_SIMILARITY: f64 = 0.834;
const SHORT_TERM_SIMILARITY: f64 = 0.77;

struct Suggestion {
    word: String,
    similarity: f64,
    distance: Option<usize>,
}

pub fn suggestions(token: &Token, wordlists: &[Arc<Wordlist>], limit: usize) -> Vec<String> {
    let term = token.normalized();
    let threshold = if term.chars().count() > 4 {
        LONG_TERM_SIMILARITY
    } else {
        SHORT_TERM_SIMILARITY
    };

    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for wordlist in wordlists {
        let Some(flat) = wordlist.flat() else {
            continue;
        };
        for word in flat.words() {
            let score = jaro_winkler(word, &term);
            if score < threshold || !seen.insert(word.clone()) {
                continue;
            }
            candidates.push(Suggestion {
                word: word.clone(),
                similarity: score,
                distance: None,
            });
        }
    }

    candidates.sort_by(|a, b| {
        b.similarity
            .partial_cmp(&a.similarity)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.word.cmp(&b.word))
    });

    let reduced = reduce_suggestions(candidates, &term, limit);
    reduced
        .into_iter()
        .map(|suggestion| token.apply_case(&suggestion.word))
        .collect()
}

fn reduce_suggestions(
    mut suggestions: Vec<Suggestion>,
    term: &str,
    limit: usize,
) -> Vec<Suggestion> {
    let mut candidates = reduce_to_mistypes(&mut suggestions, term, limit);
    if candidates.is_empty() {
        candidates = reduce_to_misspells(&mut suggestions, term, limit);
    }
    reduce_wild_suggestions(candidates)
}

fn reduce_to_mistypes(suggestions: &mut [Suggestion], term: &str, limit: usize) -> Vec<Suggestion> {
    let length = term.chars().count();
    let threshold = (((length.saturating_sub(1)) as f64) * 0.25).ceil() as usize;
    let mut result = Vec::new();
    for suggestion in suggestions {
        if result.len() >= limit {
            break;
        }
        let distance = match suggestion.distance {
            Some(value) => value,
            None => {
                let value = distance(&suggestion.word, term);
                suggestion.distance = Some(value);
                value
            }
        };
        if distance <= threshold {
            result.push(Suggestion {
                word: suggestion.word.clone(),
                similarity: suggestion.similarity,
                distance: Some(distance),
            });
        }
    }
    result
}

fn reduce_to_misspells(
    suggestions: &mut [Suggestion],
    term: &str,
    limit: usize,
) -> Vec<Suggestion> {
    let mut result = Vec::new();
    for suggestion in suggestions {
        if result.len() >= limit {
            break;
        }
        let length = term.chars().count().min(suggestion.word.chars().count());
        let distance = match suggestion.distance {
            Some(value) => value,
            None => {
                let value = distance(&suggestion.word, term);
                suggestion.distance = Some(value);
                value
            }
        };
        if length > 0 && distance < length - 1 {
            result.push(Suggestion {
                word: suggestion.word.clone(),
                similarity: suggestion.similarity,
                distance: Some(distance),
            });
        }
    }
    result
}

fn reduce_wild_suggestions(suggestions: Vec<Suggestion>) -> Vec<Suggestion> {
    if suggestions.len() <= 1 {
        return suggestions;
    }
    let threshold = suggestions.first().map(|s| s.similarity).unwrap_or(0.0) * 0.98;
    suggestions
        .into_iter()
        .filter(|suggestion| suggestion.similarity > threshold)
        .collect()
}

pub fn jaro_winkler(first: &str, second: &str) -> f64 {
    if first == second {
        return 1.0;
    }
    let a: Vec<char> = first.chars().collect();
    let b: Vec<char> = second.chars().collect();
    let a_size = a.len();
    let b_size = b.len();
    if a_size == 0 || b_size == 0 {
        return 0.0;
    }
    let longest = a_size.max(b_size);
    let window = (longest / 2).saturating_sub(1);
    let mut a_matched = vec![false; a_size];
    let mut b_matched = vec![false; b_size];

    let mut matches = 0usize;
    for i in 0..a_size {
        let start = i.saturating_sub(window);
        let stop = (i + window + 1).min(b_size);
        for j in start..stop {
            if !b_matched[j] && a[i] == b[j] {
                a_matched[i] = true;
                b_matched[j] = true;
                matches += 1;
                break;
            }
        }
    }
    if matches == 0 {
        return 0.0;
    }

    let mut transpositions = 0usize;
    let mut k = 0usize;
    for i in 0..a_size {
        if a_matched[i] {
            while k < b_size && !b_matched[k] {
                k += 1;
            }
            if k < b_size && a[i] != b[k] {
                transpositions += 1;
            }
            k += 1;
        }
    }
    transpositions /= 2;

    let m = matches as f64;
    let jaro = (m / a_size as f64 + m / b_size as f64 + (m - transpositions as f64) / m) / 3.0;
    if jaro <= 0.7 {
        return jaro;
    }
    let mut prefix = 0usize;
    let limit = a_size.min(b_size).min(4);
    while prefix < limit && a[prefix] == b[prefix] {
        prefix += 1;
    }
    jaro + prefix as f64 * 0.1 * (1.0 - jaro)
}

pub fn distance(first: &str, second: &str) -> usize {
    if first == second {
        return 0;
    }
    let a: Vec<char> = first.chars().collect();
    let b: Vec<char> = second.chars().collect();
    let a_size = a.len();
    let b_size = b.len();
    if a_size == 0 {
        return b_size;
    }
    if b_size == 0 {
        return a_size;
    }
    let max_distance = a_size + b_size;
    let mut table = vec![vec![0usize; b_size + 2]; a_size + 2];
    table[0][0] = max_distance;
    for i in 0..=a_size {
        table[i + 1][0] = max_distance;
        table[i + 1][1] = i;
    }
    for j in 0..=b_size {
        table[0][j + 1] = max_distance;
        table[1][j + 1] = j;
    }

    let mut last = std::collections::HashMap::new();
    for i in 1..=a_size {
        let mut db = 0usize;
        for j in 1..=b_size {
            let k = *last.get(&b[j - 1]).unwrap_or(&0);
            let l = db;
            let cost = if a[i - 1] == b[j - 1] {
                db = j;
                0
            } else {
                1
            };
            let mut best = table[i][j] + cost;
            best = best.min(table[i + 1][j] + 1);
            best = best.min(table[i][j + 1] + 1);
            let transposition = table[k][l] + (i - k - 1) + 1 + (j - l - 1);
            best = best.min(transposition);
            table[i + 1][j + 1] = best;
        }
        last.insert(a[i - 1], i);
    }
    table[a_size + 1][b_size + 1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::file::File;
    use crate::paths::Library;
    use crate::test_support::temp_dir;
    use crate::tokenizer::Token;
    use std::path::PathBuf;
    use std::sync::{Arc, OnceLock};

    fn english() -> &'static [Arc<Wordlist>] {
        static ENGLISH: OnceLock<Vec<Arc<Wordlist>>> = OnceLock::new();
        ENGLISH.get_or_init(|| {
            let library = Library::from_env();
            vec![Arc::new(Wordlist::bundled(
                &library,
                library.wordlist("english"),
            ))]
        })
    }

    fn token_in(file: Arc<File>, text: &str) -> Token {
        Token {
            text: text.to_string(),
            line_text: text.to_string(),
            line_number: 1,
            char_offset: 0,
            byte_offset: 0,
            absolute_byte_offset: 0,
            file,
        }
    }

    fn dummy_token(text: &str) -> Token {
        token_in(
            Arc::new(File::new(PathBuf::from("check.txt"), PathBuf::from("."))),
            text,
        )
    }

    fn suggested(text: &str) -> Vec<String> {
        suggestions(&dummy_token(text), english(), 5)
    }

    #[test]
    fn jaro_winkler_known_values() {
        assert!((jaro_winkler("martha", "marhta") - 0.9611).abs() < 0.001);
        assert_eq!(jaro_winkler("same", "same"), 1.0);
        assert_eq!(jaro_winkler("abc", ""), 0.0);
    }

    #[test]
    fn damerau_levenshtein_counts_transpositions() {
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("ca", "ac"), 1);
        assert_eq!(distance("same", "same"), 0);
        assert_eq!(distance("", "abc"), 3);
    }

    #[test]
    fn provides_suggestions() {
        assert_eq!(
            suggested("unword"),
            vec!["unworded", "unworked", "unwormed", "unwork", "unworn"]
        );
    }

    #[test]
    fn follows_the_words_case() {
        assert_eq!(
            suggested("UNWORD"),
            vec!["UNWORDED", "UNWORKED", "UNWORMED", "UNWORK", "UNWORN"]
        );
        assert_eq!(
            suggested("Unword"),
            vec!["Unworded", "Unworked", "Unwormed", "Unwork", "Unworn"]
        );
        assert_eq!(
            suggested("UnWord"),
            vec!["unworded", "unworked", "unwormed", "unwork", "unworn"]
        );
    }

    #[test]
    fn narrows_by_edit_distance() {
        assert_eq!(suggested("dolar"), vec!["dollar", "dola"]);
        assert_eq!(suggested("foa"), vec!["foal", "foam", "fola"]);
        assert_eq!(suggested("acn"), vec!["acne"]);
        assert_eq!(suggested("donoore"), vec!["donor"]);
        assert_eq!(suggested("antoeuheapl"), vec!["antechapel"]);
        assert_eq!(suggested("dolares"), vec!["doles", "dollars", "dolores"]);
        assert_eq!(suggested("amet"), vec!["ament", "armet"]);
        assert_eq!(suggested("hellooo"), vec!["hello"]);
    }

    #[test]
    fn returns_nothing_when_nothing_is_close() {
        assert!(suggested("thiswordisoutsidethethreshould").is_empty());
        assert!(suggested("thisisanimpossibleword").is_empty());
    }

    #[test]
    fn gives_suggestions_relevant_to_ruby() {
        let dir = temp_dir("suggest-ruby");
        let path = dir.join("foo.rb");
        std::fs::write(&path, "constx").expect("write the fixture");
        let file = Arc::new(File::new(path, dir.clone()));
        let config = Config::new(dir, None);
        let wordlists = config.wordlists_for(&file);
        assert_eq!(
            suggestions(&token_in(file, "constx"), &wordlists, 5),
            vec!["const"]
        );
    }
}
