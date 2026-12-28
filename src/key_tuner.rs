// The naive-Bayes classifier that decides whether a run of characters looks
// like a key rather than a word, with the feature extraction the training
// data was built from.

use crate::fx_hash::FxHashMap;
use crate::paths::Library;
use crate::yaml::{self, Yaml};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Mutex;

const VOWELS: &str = "aeiouAEIOU";
const CONSONANTS: &str = "bcdfghjklmnpqrstvwxyzBCDFGHJKLMNPQRSTVWXYZ";
const BASE64: &str = "aeiouAEIOUbcdfghjklmnpqrstvwxyzBCDFGHJKLMNPQRSTVWXYZ0123456789-_+/=";
const FEATURE_LETTERS: [u8; 11] = *b"+-_/AzZqQXx";
const FEATURE_LETTER_NAMES: [&str; 11] = [
    ":+", ":-", ":_", ":/", ":A", ":z", ":Z", ":q", ":Q", ":X", ":x",
];

#[derive(Clone, Debug)]
pub struct FeatureStats {
    pub standard_deviation: f64,
    pub mean: f64,
    pub variance: f64,
}

/// The training data as tables: each class, in order, with its features.
pub struct Classifier {
    num_classes: i64,
    classes: &'static [(&'static str, &'static [(&'static str, FeatureStats)])],
}

// `CLASSIFIER`: `data/spellr/key_tuner/data.yml`, compiled by build.rs.
include!(concat!(env!("OUT_DIR"), "/classifier.rs"));

type Statistics = HashMap<Cow<'static, str>, FeatureStats>;

pub struct NaiveBayes {
    feature_set: HashMap<Cow<'static, str>, Statistics>,
    num_classes: f64,
    classes: Vec<Cow<'static, str>>,
    heuristic_weight: f64,
    cache: Mutex<FxHashMap<String, bool>>,
}

impl NaiveBayes {
    /// The embedded data comes from the tables build.rs compiled; a disk
    /// tree's `data.yml` is parsed at run time.
    pub fn load(library: &Library, heuristic_weight: i32) -> NaiveBayes {
        let (num_classes, classes, feature_set) = match library {
            Library::Embedded => from_tables(&CLASSIFIER),
            Library::Disk(_) => from_yaml(library),
        };
        NaiveBayes {
            feature_set,
            num_classes,
            classes,
            heuristic_weight: 10f64.powi(heuristic_weight),
            cache: Mutex::new(FxHashMap::default()),
        }
    }

    pub fn key(&self, string: &str) -> bool {
        if let Ok(cache) = self.cache.lock() {
            if let Some(answer) = cache.get(string) {
                return *answer;
            }
        }
        let answer = self
            .classify(&PossibleKey::new(string).features())
            .starts_with("key");
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(string.to_string(), answer);
        }
        answer
    }

    fn feature_probability(&self, feature: &str, value: f64, class_name: &str) -> f64 {
        let Some(statistics) = self
            .feature_set
            .get(class_name)
            .and_then(|features| features.get(feature))
        else {
            return 0.0;
        };
        gaussian_probability(
            value,
            statistics.standard_deviation,
            statistics.mean,
            statistics.variance,
        )
    }

    fn class_probability(&self, features: &[(&str, f64)], class_name: &str) -> f64 {
        let mut result = 1.0;
        for (feature, value) in features {
            result *= self.feature_probability(feature, *value, class_name);
        }
        if class_name.starts_with("key_") {
            result *= self.heuristic_weight;
        }
        result * (1.0 / self.num_classes)
    }

    fn classify(&self, features: &[(&str, f64)]) -> &str {
        let mut best = "";
        let mut best_value = f64::NEG_INFINITY;
        for class_name in &self.classes {
            let value = self.class_probability(features, class_name);
            if value > best_value {
                best_value = value;
                best = class_name;
            }
        }
        best
    }
}

type Parts = (
    f64,
    Vec<Cow<'static, str>>,
    HashMap<Cow<'static, str>, Statistics>,
);

fn from_tables(classifier: &'static Classifier) -> Parts {
    let classes = classifier
        .classes
        .iter()
        .map(|(name, _)| Cow::Borrowed(*name))
        .collect();
    let feature_set = classifier
        .classes
        .iter()
        .map(|(name, features)| {
            let statistics = features
                .iter()
                .map(|(feature, stats)| (Cow::Borrowed(*feature), stats.clone()))
                .collect();
            (Cow::Borrowed(*name), statistics)
        })
        .collect();
    (classifier.num_classes as f64, classes, feature_set)
}

fn from_yaml(library: &Library) -> Parts {
    let text = library
        .read(&library.classifier_data())
        .map(|bytes| String::from_utf8_lossy(bytes.as_ref()).into_owned())
        .unwrap_or_default();
    let document = yaml::parse(&text);
    let num_classes = document
        .get(":num_classes")
        .and_then(Yaml::as_i64)
        .unwrap_or(0) as f64;
    let classes: Vec<String> = document
        .get(":classes")
        .map(Yaml::string_list)
        .unwrap_or_default();

    let mut feature_set = HashMap::new();
    if let Some(all) = document.get(":feature_set") {
        for class_name in &classes {
            let mut statistics = HashMap::new();
            if let Some(Yaml::Map(features)) = all.get(class_name) {
                for (feature, values) in features {
                    let stat = |key: &str| values.get(key).and_then(Yaml::as_f64).unwrap_or(0.0);
                    let stats = FeatureStats {
                        standard_deviation: stat(":standard_deviation"),
                        mean: stat(":mean"),
                        variance: stat(":variance"),
                    };
                    statistics.insert(Cow::Owned(feature.clone()), stats);
                }
            }
            feature_set.insert(Cow::Owned(class_name.clone()), statistics);
        }
    }
    let classes = classes.into_iter().map(Cow::Owned).collect();
    (num_classes, classes, feature_set)
}

fn gaussian_probability(value: f64, standard_deviation: f64, mean: f64, variance: f64) -> f64 {
    if standard_deviation == 0.0 {
        return if mean == value { 1.0 } else { 0.0 };
    }
    let difference = value - mean;
    let exponent = -(difference * difference) / (2.0 * variance);
    (1.0 / (2.0 * std::f64::consts::PI * variance).sqrt()) * exponent.exp()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CharacterSet {
    Hex,
    Lower36,
    Upper36,
    Base64,
}

impl CharacterSet {
    fn size(self) -> usize {
        match self {
            CharacterSet::Hex => 16,
            CharacterSet::Lower36 | CharacterSet::Upper36 => 36,
            CharacterSet::Base64 => 64,
        }
    }
}

/// Counts of each ASCII byte; every feature only asks about ASCII characters.
type AsciiCounts = [usize; 128];

pub struct PossibleKey<'a> {
    string: &'a str,
}

impl<'a> PossibleKey<'a> {
    pub fn new(string: &'a str) -> PossibleKey<'a> {
        PossibleKey { string }
    }

    pub fn length(&self) -> usize {
        self.string.chars().count()
    }

    /// The features in the order the classifier multiplies them, which
    /// matters for the floating-point result.
    pub fn features(&self) -> Vec<(&'static str, f64)> {
        let counts = self.letter_count();
        let differences = self.letter_frequency_difference(&counts);
        let mut result = Vec::with_capacity(46);
        for (letter, name) in FEATURE_LETTERS.iter().zip(FEATURE_LETTER_NAMES) {
            result.push((name, differences[*letter as usize]));
        }
        result.push((":equal", counts[b'=' as usize] as f64));
        result.push((":length", self.length() as f64));
        let set = self.character_set();
        for (name, which) in [
            (":hex", CharacterSet::Hex),
            (":lower36", CharacterSet::Lower36),
            (":upper36", CharacterSet::Upper36),
            (":base64", CharacterSet::Base64),
        ] {
            result.push((name, if set == Some(which) { 1.0 } else { 0.0 }));
        }

        let bytes = self.string.as_bytes();
        let title = title_run_lengths(bytes);
        let lower = run_lengths(bytes, |byte| byte.is_ascii_lowercase());
        let upper = run_lengths(bytes, |byte| byte.is_ascii_uppercase());
        let alpha = run_lengths(bytes, |byte| byte.is_ascii_alphabetic());
        let alnum = run_lengths(bytes, |byte| byte.is_ascii_alphanumeric());
        let digit = run_lengths(bytes, |byte| byte.is_ascii_digit());

        result.push((":mean_title_chunk_size", mean_len(&title)));
        result.push((":variance_title_chunk_size", variance_len(&title)));
        result.push((":max_title_chunk_size", maximum_len(&title)));
        result.push((":mean_lower_chunk_size", mean_len(&lower)));
        result.push((":variance_lower_chunk_size", variance_len(&lower)));
        result.push((":mean_upper_chunk_size", mean_len(&upper)));
        result.push((":variance_upper_chunk_size", variance_len(&upper)));
        result.push((":mean_alpha_chunk_size", mean_len(&alpha)));
        result.push((":variance_alpha_chunk_size", variance_len(&alpha)));
        result.push((":mean_alnum_chunk_size", mean_len(&alnum)));
        result.push((":variance_alnum_chunk_size", variance_len(&alnum)));
        result.push((":mean_digit_chunk_size", mean_len(&digit)));
        result.push((":variance_digit_chunk_size", variance_len(&digit)));
        result.push((":vowel_consonant_ratio", vowel_consonant_ratio(&counts)));
        result.push((":alpha_chunks", alpha.len() as f64));
        result.push((":alnum_chunks", alnum.len() as f64));
        result.push((":digit_chunks", digit.len() as f64));
        result.push((":title_chunks", title.len() as f64));
        // In BASE64 order, as the reference's insertion-ordered hash sums them.
        let difference_values: Vec<f64> = BASE64
            .bytes()
            .map(|byte| differences[byte as usize])
            .collect();
        result.push((
            ":mean_letter_frequency_difference",
            mean_f64(&difference_values),
        ));
        // The reference names this a variance but computes the maximum.
        result.push((
            ":variance_letter_frequency_difference",
            maximum_f64(&difference_values),
        ));
        result
    }

    fn character_set(&self) -> Option<CharacterSet> {
        let string = self.string;
        if string.is_empty() {
            return None;
        }
        if string
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
        {
            return Some(CharacterSet::Hex);
        }
        if string
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        {
            return Some(CharacterSet::Lower36);
        }
        if string
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        {
            return Some(CharacterSet::Upper36);
        }
        let trimmed = string.trim_end_matches('=');
        let padding = string.len() - trimmed.len();
        if padding <= 2
            && !trimmed.is_empty()
            && trimmed.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'+' | b'/')
            })
        {
            return Some(CharacterSet::Base64);
        }
        None
    }

    fn ideal_letter_frequency(&self) -> f64 {
        match self.character_set() {
            None => f64::INFINITY,
            Some(set) => (1.0 / set.size() as f64) * self.length() as f64,
        }
    }

    fn letter_count(&self) -> AsciiCounts {
        let mut counts = [0; 128];
        for byte in self.string.bytes().filter(u8::is_ascii) {
            counts[byte as usize] += 1;
        }
        counts
    }

    /// For each BASE64 character, how far its frequency is from the ideal
    /// for the string's character set; zero for any other byte.
    fn letter_frequency_difference(&self, counts: &AsciiCounts) -> [f64; 128] {
        let ideal = self.ideal_letter_frequency();
        let length = self.length();
        let mut differences = [0.0; 128];
        for byte in BASE64.bytes() {
            let frequency = if length == 0 {
                0.0
            } else {
                counts[byte as usize] as f64 / length as f64
            };
            differences[byte as usize] = (frequency - ideal).abs();
        }
        differences
    }
}

fn vowel_consonant_ratio(counts: &AsciiCounts) -> f64 {
    let total =
        |letters: &str| -> usize { letters.bytes().map(|byte| counts[byte as usize]).sum() };
    let vowels = total(VOWELS);
    let consonants = total(CONSONANTS);
    // Integer division, as in the reference.
    (vowels / consonants.max(1)) as f64
}

/// The lengths of the maximal runs of bytes matching `predicate`. Every
/// predicate is ASCII-only, so byte lengths equal character counts.
fn run_lengths(bytes: &[u8], predicate: impl Fn(u8) -> bool) -> Vec<usize> {
    bytes
        .split(|byte| !predicate(*byte))
        .filter(|run| !run.is_empty())
        .map(<[u8]>::len)
        .collect()
}

/// The lengths of runs of an uppercase letter followed by lowercase ones.
fn title_run_lengths(bytes: &[u8]) -> Vec<usize> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_uppercase()
            && bytes.get(index + 1).is_some_and(u8::is_ascii_lowercase)
        {
            let start = index;
            index += 1;
            while bytes.get(index).is_some_and(u8::is_ascii_lowercase) {
                index += 1;
            }
            result.push(index - start);
        } else {
            index += 1;
        }
    }
    result
}

fn mean_len(lengths: &[usize]) -> f64 {
    if lengths.is_empty() {
        return 0.0;
    }
    lengths.iter().sum::<usize>() as f64 / lengths.len() as f64
}

fn variance_len(lengths: &[usize]) -> f64 {
    if lengths.is_empty() {
        return 0.0;
    }
    let average = mean_len(lengths);
    let total: f64 = lengths
        .iter()
        .map(|length| {
            let difference = average - *length as f64;
            difference * difference
        })
        .sum();
    total / lengths.len() as f64
}

fn maximum_len(lengths: &[usize]) -> f64 {
    lengths.iter().max().map_or(0.0, |length| *length as f64)
}

fn mean_f64(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

fn maximum_f64(values: &[f64]) -> f64 {
    values
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max)
        .max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifier_loads() {
        let library = crate::paths::Library::from_env();
        let bayes = NaiveBayes::load(&library, 5);
        assert_eq!(bayes.classes.len(), 8);
        assert_eq!(bayes.classes[0], "not_key_lower36");
        for class in &bayes.classes {
            assert_eq!(bayes.feature_set.get(class).map(HashMap::len), Some(37));
        }
        assert_eq!(PossibleKey::new("e2mmap").features().len(), 37);
        assert!(bayes.key("e2mmap"));
        assert!(bayes.key("bac1fed"));
        assert!(bayes.key("abc123def456"));
    }

    #[test]
    fn the_compiled_tables_match_the_yaml() {
        let library =
            Library::Disk(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data"));
        let (yaml_classes_count, yaml_classes, yaml_features) = from_yaml(&library);
        let (num_classes, classes, features) = from_tables(&CLASSIFIER);
        assert_eq!(num_classes, yaml_classes_count);
        assert_eq!(classes, yaml_classes);
        assert_eq!(features.len(), yaml_features.len());
        for (class, statistics) in &yaml_features {
            let compiled = &features[class];
            assert_eq!(compiled.len(), statistics.len(), "{class}");
            for (feature, stats) in statistics {
                let other = &compiled[feature];
                assert_eq!(
                    (other.standard_deviation, other.mean, other.variance),
                    (stats.standard_deviation, stats.mean, stats.variance),
                    "{class} {feature}"
                );
            }
        }
    }

    #[test]
    fn possible_key_without_a_character_set() {
        let possible = PossibleKey::new("caf\u{e9}");
        assert!(possible.character_set().is_none());
        assert!(possible.ideal_letter_frequency().is_infinite());
    }

    #[test]
    fn measures_runs_and_title_runs() {
        let bytes = "oneTWO12six\u{e9}xIsNiceA".as_bytes();
        assert_eq!(
            run_lengths(bytes, |byte| byte.is_ascii_lowercase()),
            [3, 3, 1, 1, 3]
        );
        assert_eq!(run_lengths(bytes, |byte| byte.is_ascii_digit()), [2]);
        assert_eq!(run_lengths(b"", |byte| byte.is_ascii_digit()), [0usize; 0]);
        assert_eq!(title_run_lengths(bytes), [2, 4]);
        assert_eq!(title_run_lengths(b"ABC"), [0usize; 0]);
    }

    #[test]
    fn character_sets_and_counts() {
        assert_eq!(
            PossibleKey::new("dead-beef").character_set(),
            Some(CharacterSet::Hex)
        );
        assert_eq!(
            PossibleKey::new("abc123xyz").character_set(),
            Some(CharacterSet::Lower36)
        );
        assert_eq!(
            PossibleKey::new("ABC123XYZ").character_set(),
            Some(CharacterSet::Upper36)
        );
        assert_eq!(
            PossibleKey::new("aB+/c==").character_set(),
            Some(CharacterSet::Base64)
        );
        assert_eq!(PossibleKey::new("aB+/c===").character_set(), None);
        let counts = PossibleKey::new("eat==\u{e9}").letter_count();
        assert_eq!(counts[b'=' as usize], 2);
        assert_eq!(vowel_consonant_ratio(&counts), 2.0);
    }

    #[test]
    fn classifies_character_sets() {
        let library = crate::paths::Library::from_env();
        let bayes = NaiveBayes::load(&library, 5);
        assert!(!bayes.key("caf\u{e9}"));
        assert!(!bayes.key("a7c\u{e9}2xX"));
        assert!(bayes.key("XXXX1345ZZZZ1"));
        assert!(bayes.key("xxxx1345zzzz"));
    }

    #[test]
    fn gaussian_probability_edges() {
        assert_eq!(gaussian_probability(1.0, 0.0, 1.0, 0.0), 1.0);
        assert_eq!(gaussian_probability(0.0, 0.0, 1.0, 0.0), 0.0);
        let deviation = 0.1f64.sqrt();
        assert!((gaussian_probability(0.9, deviation, 1.0, 0.1) - 1.2000389484301361).abs() < 1e-6);
        assert!(
            (gaussian_probability(0.0, deviation, 1.0, 0.1) - 0.008500366602520345).abs() < 1e-6
        );
        assert!(gaussian_probability(1000.0, deviation, 1.0, 0.1).abs() < 1e-6);
    }
}
