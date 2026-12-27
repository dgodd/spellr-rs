// FxHash, the multiply-rotate hasher rustc uses: much cheaper than the
// default SipHash for the short word keys of the membership caches. It is
// not DoS-resistant, which does not matter for words read from checked files.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

#[derive(Default)]
pub struct FxHasher(u64);

impl FxHasher {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(SEED);
    }
}

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.add(u64::from_le_bytes(*word));
        }
        for &byte in rest {
            self.add(u64::from(byte));
        }
    }

    fn write_u8(&mut self, byte: u8) {
        self.add(u64::from(byte));
    }

    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

pub type FxHashMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{BuildHasher, Hash};

    fn hash<T: Hash + ?Sized>(value: &T) -> u64 {
        BuildHasherDefault::<FxHasher>::default().hash_one(value)
    }

    #[test]
    fn equal_keys_hash_equally_and_close_keys_differ() {
        assert_eq!(hash("wordlist"), hash(&"wordlist".to_string()));
        assert_ne!(hash("wordlist"), hash("wordList"));
        assert_ne!(hash("ab"), hash("ba"));
        assert_ne!(hash(""), hash("a"));
    }

    #[test]
    fn works_as_a_map() {
        let mut map = FxHashMap::default();
        for index in 0..1000 {
            map.insert(format!("word{index}"), index);
        }
        assert_eq!(map.len(), 1000);
        assert_eq!(map.get("word123"), Some(&123));
        assert_eq!(map.get("word1000"), None);
    }
}
