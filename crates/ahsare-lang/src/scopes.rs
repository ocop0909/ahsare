//! The hasher used for the interpreter's name tables.

use std::hash::{BuildHasherDefault, Hasher};

/// Hasher for tables keyed by names of the program (functions, script-level names). The keys
/// come from the program's own text, so the flood resistance of the standard hasher buys
/// nothing here, and it costs more than the rest of a name lookup together.
#[derive(Default, Clone, Copy)]
pub(crate) struct NameHasher(u64);

const NAME_HASH_SEED: u64 = 0x517c_c1b7_2722_0a95;

impl NameHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(NAME_HASH_SEED);
    }
}

impl Hasher for NameHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.add(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut word = [0u8; 8];
            word[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(word));
        }
    }

    #[inline]
    fn write_u8(&mut self, byte: u8) {
        self.add(u64::from(byte));
    }

    #[inline]
    fn finish(&self) -> u64 {
        // The table takes its bucket from the low bits and its tag from the high ones; the
        // multiplication above mixes upwards only, so fold the high half down.
        self.0 ^ (self.0 >> 32)
    }
}

pub(crate) type NameMap<V> = std::collections::HashMap<String, V, BuildHasherDefault<NameHasher>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_map_finds_its_keys() {
        let mut map: NameMap<usize> = NameMap::default();
        for i in 0..2000 {
            map.insert(format!("name_{i}"), i);
            map.insert("x".repeat(i % 40 + 1) + &i.to_string(), i);
        }
        for i in 0..2000 {
            assert_eq!(map.get(format!("name_{i}").as_str()), Some(&i));
        }
        assert!(!map.contains_key("name_2000"));
    }
}
