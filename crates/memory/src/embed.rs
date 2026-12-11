//! Vectors for search, made on this machine with no model: the words and word pairs of a
//! text hashed into a fixed number of signed buckets, then scaled to length one. Texts
//! that share words point the same way. A learned embedding can take its place later
//! under another model name; the vectors of each model are kept apart.

use crate::text::words;

/// The name vectors of this kind are stored under.
pub(crate) const MODEL: &str = "memory/hashed-1024-v1";
pub(crate) const DIMS: usize = 1024;

/// FNV-1a, 64 bits: stable across builds and platforms.
fn fnv(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub(crate) fn embed(text: &str) -> Vec<f32> {
    let words = words(text);
    let mut v = vec![0f32; DIMS];
    let mut add = |feature: &str| {
        let h = fnv(feature);
        let i = (h % DIMS as u64) as usize;
        v[i] += if h >> 63 == 0 { 1.0 } else { -1.0 };
    };
    for w in &words {
        add(w);
    }
    for pair in words.windows(2) {
        add(&format!("{} {}", pair[0], pair[1]));
    }
    let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if length > 0.0 {
        v.iter_mut().for_each(|x| *x /= length);
    }
    v
}

pub(crate) fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub(crate) fn to_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub(crate) fn from_bytes(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_that_share_words_point_the_same_way() {
        let a = embed("the burn-down chart looks better");
        let b = embed("bring the burn-down chart");
        let c = embed("vendor contract renewal");
        assert!(cosine(&a, &b) > cosine(&a, &c));
        assert!((cosine(&a, &a) - 1.0).abs() < 1e-5);
        assert_eq!(from_bytes(&to_bytes(&a)), a);
    }
}
