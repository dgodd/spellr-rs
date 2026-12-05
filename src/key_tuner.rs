// The naive-Bayes classifier that decides whether a run of characters looks
// like a key rather than a word, with the feature extraction the training
// data was built from.

use crate::paths::Library;
use crate::yaml::{self, Yaml};
use std::collections::HashMap;
use std::sync::Mutex;

const VOWELS: &str = "aeiouAEIOU";
const CONSONANTS: &str = "bcdfghjklmnpqrstvwxyzBCDFGHJKLMNPQRSTVWXYZ";
const BASE64: &str = "aeiouAEIOUbcdfghjklmnpqrstvwxyzBCDFGHJKLMNPQRSTVWXYZ0123456789-_+/=";
const FEATURE_LETTERS: [char; 11] = ['+', '-', '_', '/', 'A', 'z', 'Z', 'q', 'Q', 'X', 'x'];

#[derive(Clone, Debug)]
pub struct FeatureStats {
    pub standard_deviation: f64,
    pub mean: f64,
    pub variance: f64,
}

pub struct NaiveBayes {
    feature_set: HashMap<String, HashMap<String, FeatureStats>>,
    num_classes: f64,
    classes: Vec<String>,
    heuristic_weight: f64,
    cache: Mutex<HashMap<String, bool>>,
}

impl NaiveBayes {
    pub fn load(library: &Library, heuristic_weight: i32) -> NaiveBayes {
        let text = library
            .read(&library.classifier_data())
            .map(|bytes| String::from_utf8_lossy(bytes.as_ref()).into_owned())
            .unwrap_or_default();
        let document = yaml::parse(&text);
        let num_classes = document
            .get(":num_classes")
            .and_then(Yaml::as_i64)
            .unwrap_or(0) as f64;
        let classes = document
            .get(":classes")
            .map(Yaml::string_list)
            .unwrap_or_default();

        let mut feature_set = HashMap::new();
        if let Some(all) = document.get(":feature_set") {
            for class_name in &classes {
                let mut statistics = HashMap::new();
                if let Some(Yaml::Map(features)) = all.get(class_name) {
                    for (feature, values) in features {
                        let stats = FeatureStats {
                            standard_deviation: values
                                .get(":standard_deviation")
                                .and_then(Yaml::as_f64)
                                .unwrap_or(0.0),
                            mean: values.get(":mean").and_then(Yaml::as_f64).unwrap_or(0.0),
                            variance: values
                                .get(":variance")
                                .and_then(Yaml::as_f64)
                                .unwrap_or(0.0),
                        };
                        statistics.insert(feature.clone(), stats);
                    }
                }
                feature_set.insert(class_name.clone(), statistics);
            }
        }

        NaiveBayes {
            feature_set,
            num_classes,
            classes,
            heuristic_weight: 10f64.powi(heuristic_weight),
            cache: Mutex::new(HashMap::new()),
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

    fn class_probability(&self, features: &[(String, f64)], class_name: &str) -> f64 {
        let mut result = 1.0;
        for (feature, value) in features {
            result *= self.feature_probability(feature, *value, class_name);
        }
        if class_name.starts_with("key_") {
            result *= self.heuristic_weight;
        }
        result * (1.0 / self.num_classes)
    }

    fn classify(&self, features: &[(String, f64)]) -> String {
        let mut best = String::new();
        let mut best_value = f64::NEG_INFINITY;
        for class_name in &self.classes {
            let value = self.class_probability(features, class_name);
            if value > best_value {
                best_value = value;
                best = class_name.clone();
            }
        }
        best
    }
}

fn gaussian_probability(value: f64, standard_deviation: f64, mean: f64, variance: f64) -> f64 {
    if standard_deviation == 0.0 {
        return if mean == value { 1.0 } else { 0.0 };
    }
    let difference = value - mean;
    let exponent = -(difference * difference) / (2.0 * variance);
    (1.0 / (2.0 * std::f64::consts::PI * variance).sqrt()) * exponent.exp()
}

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

    pub fn features(&self) -> Vec<(String, f64)> {
        let mut result = Vec::with_capacity(46);
        let differences = self.letter_frequency_difference();
        for letter in FEATURE_LETTERS {
            result.push((
                format!(":{letter}"),
                *differences.get(&letter).unwrap_or(&0.0),
            ));
        }
        let counts = self.letter_count();
        result.push((":equal".to_string(), *counts.get(&'=').unwrap_or(&0) as f64));
        result.push((":length".to_string(), self.length() as f64));
        let set = self.character_set();
        result.push((
            ":hex".to_string(),
            if set == Some("hex") { 1.0 } else { 0.0 },
        ));
        result.push((
            ":lower36".to_string(),
            if set == Some("lower36") { 1.0 } else { 0.0 },
        ));
        result.push((
            ":upper36".to_string(),
            if set == Some("upper36") { 1.0 } else { 0.0 },
        ));
        result.push((
            ":base64".to_string(),
            if set == Some("base64") { 1.0 } else { 0.0 },
        ));

        let title = self.title_chunks();
        let lower = self.lower_chunks();
        let upper = self.upper_chunks();
        let alpha = self.alpha_chunks();
        let alnum = self.alnum_chunks();
        let digit = self.digit_chunks();

        result.push((":mean_title_chunk_size".to_string(), mean_len(&title)));
        result.push((
            ":variance_title_chunk_size".to_string(),
            variance_len(&title),
        ));
        result.push((":max_title_chunk_size".to_string(), maximum_len(&title)));
        result.push((":mean_lower_chunk_size".to_string(), mean_len(&lower)));
        result.push((
            ":variance_lower_chunk_size".to_string(),
            variance_len(&lower),
        ));
        result.push((":mean_upper_chunk_size".to_string(), mean_len(&upper)));
        result.push((
            ":variance_upper_chunk_size".to_string(),
            variance_len(&upper),
        ));
        result.push((":mean_alpha_chunk_size".to_string(), mean_len(&alpha)));
        result.push((
            ":variance_alpha_chunk_size".to_string(),
            variance_len(&alpha),
        ));
        result.push((":mean_alnum_chunk_size".to_string(), mean_len(&alnum)));
        result.push((
            ":variance_alnum_chunk_size".to_string(),
            variance_len(&alnum),
        ));
        result.push((":mean_digit_chunk_size".to_string(), mean_len(&digit)));
        result.push((
            ":variance_digit_chunk_size".to_string(),
            variance_len(&digit),
        ));
        result.push((
            ":vowel_consonant_ratio".to_string(),
            self.vowel_consonant_ratio(),
        ));
        result.push((":alpha_chunks".to_string(), alpha.len() as f64));
        result.push((":alnum_chunks".to_string(), alnum.len() as f64));
        result.push((":digit_chunks".to_string(), digit.len() as f64));
        result.push((":title_chunks".to_string(), title.len() as f64));
        let difference_values: Vec<f64> = differences.values().copied().collect();
        result.push((
            ":mean_letter_frequency_difference".to_string(),
            mean_f64(&difference_values),
        ));
        result.push((
            ":variance_letter_frequency_difference".to_string(),
            maximum_f64(&difference_values),
        ));
        result
    }

    fn character_set(&self) -> Option<&'static str> {
        if !self.string.is_empty()
            && self
                .string
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == '-')
        {
            return Some("hex");
        }
        if !self.string.is_empty()
            && self
                .string
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        {
            return Some("lower36");
        }
        if !self.string.is_empty()
            && self
                .string
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            return Some("upper36");
        }
        let trimmed = self.string.trim_end_matches('=');
        let padding = self.string.len() - trimmed.len();
        if padding <= 2
            && !trimmed.is_empty()
            && trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '+' || c == '/')
        {
            return Some("base64");
        }
        None
    }

    fn character_set_total(&self) -> usize {
        match self.character_set() {
            Some("hex") => 16,
            Some("lower36") | Some("upper36") => 36,
            Some("base64") => 64,
            _ => 0,
        }
    }

    fn ideal_letter_frequency(&self) -> f64 {
        let total = self.character_set_total();
        if total == 0 {
            f64::INFINITY
        } else {
            (1.0 / total as f64) * self.length() as f64
        }
    }

    fn letter_count(&self) -> HashMap<char, usize> {
        let mut counts = HashMap::new();
        for c in self.string.chars() {
            *counts.entry(c).or_insert(0) += 1;
        }
        counts
    }

    fn letter_frequency_difference(&self) -> HashMap<char, f64> {
        let counts = self.letter_count();
        let ideal = self.ideal_letter_frequency();
        let length = self.length();
        let mut differences = HashMap::new();
        for c in BASE64.chars() {
            let frequency = if length == 0 {
                0.0
            } else {
                *counts.get(&c).unwrap_or(&0) as f64 / length as f64
            };
            differences.insert(c, (frequency - ideal).abs());
        }
        differences
    }

    fn vowel_consonant_ratio(&self) -> f64 {
        let counts = self.letter_count();
        let mut vowels = 0usize;
        let mut consonants = 0usize;
        for c in VOWELS.chars() {
            vowels += *counts.get(&c).unwrap_or(&0);
        }
        for c in CONSONANTS.chars() {
            consonants += *counts.get(&c).unwrap_or(&0);
        }
        (vowels / if consonants == 0 { 1 } else { consonants }) as f64
    }

    fn digit_chunks(&self) -> Vec<String> {
        scan_runs(self.string, |c| c.is_ascii_digit())
    }

    fn title_chunks(&self) -> Vec<String> {
        let chars: Vec<char> = self.string.chars().collect();
        let mut result = Vec::new();
        let mut index = 0;
        while index < chars.len() {
            if chars[index].is_ascii_uppercase()
                && index + 1 < chars.len()
                && chars[index + 1].is_ascii_lowercase()
            {
                let start = index;
                index += 1;
                while index < chars.len() && chars[index].is_ascii_lowercase() {
                    index += 1;
                }
                result.push(chars[start..index].iter().collect());
            } else {
                index += 1;
            }
        }
        result
    }

    fn lower_chunks(&self) -> Vec<String> {
        scan_runs(self.string, |c| c.is_ascii_lowercase())
    }

    fn upper_chunks(&self) -> Vec<String> {
        scan_runs(self.string, |c| c.is_ascii_uppercase())
    }

    fn alpha_chunks(&self) -> Vec<String> {
        scan_runs(self.string, |c| c.is_ascii_alphabetic())
    }

    fn alnum_chunks(&self) -> Vec<String> {
        scan_runs(self.string, |c| c.is_ascii_alphanumeric())
    }
}

fn scan_runs<F: Fn(char) -> bool>(text: &str, predicate: F) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut result = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if predicate(chars[index]) {
            let start = index;
            while index < chars.len() && predicate(chars[index]) {
                index += 1;
            }
            result.push(chars[start..index].iter().collect());
        } else {
            index += 1;
        }
    }
    result
}

fn mean_len(values: &[String]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let total: usize = values.iter().map(String::len).sum();
    total as f64 / values.len() as f64
}

fn variance_len(values: &[String]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let average = mean_len(values);
    let total: f64 = values
        .iter()
        .map(|value| {
            let difference = average - value.len() as f64;
            difference * difference
        })
        .sum();
    total / values.len() as f64
}

fn maximum_len(values: &[String]) -> f64 {
    values
        .iter()
        .map(String::len)
        .max()
        .map(|value| value as f64)
        .unwrap_or(0.0)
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
    fn possible_key_without_a_character_set() {
        let possible = PossibleKey::new("caf\u{e9}");
        assert!(possible.character_set().is_none());
        assert_eq!(possible.character_set_total(), 0);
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
