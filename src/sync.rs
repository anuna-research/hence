// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! Set-union sync primitives: form identity and bloom filter.
//!
//! Forms are identified by their SHA-256 content hash ([`FormId`]).
//! Bloom filters enable efficient delta detection during sync
//! without exchanging full hash sets.
//!
//! Implements CON-007.1 (form identity and bloom filter parameters).

use sha2::{Digest, Sha256};

// ── Form identity ──────────────────────────────────────────────

/// Content-addressed identity of an SPL form — SHA-256(canonical_form_bytes).
pub type FormId = [u8; 32];

/// Compute the identity of an SPL form.
///
/// The form_id is `SHA-256(form_bytes)`, providing a unique 32-byte
/// content hash for deduplication and sync.
pub fn form_id(form: &str) -> FormId {
    let mut hasher = Sha256::new();
    hasher.update(form.as_bytes());
    hasher.finalize().into()
}

// ── Bloom filter ───────────────────────────────────────────────

/// Bits per element in the bloom filter.
const BITS_PER_ELEMENT: usize = 10;

/// Number of hash functions (k=7, optimal for 10 bits/element).
const NUM_HASHES: u32 = 7;

/// Bloom filter for efficient set membership testing.
///
/// Parameters (from REQ-007.1 / CON-007.1):
/// - 10 bits per element
/// - k=7 hash functions (double hashing via Kirsch-Mitzenmacker)
/// - FPR ≈ 0.8% at capacity
/// - Size: `ceil(10 * n / 8)` bytes
#[derive(Debug, Clone)]
pub struct BloomFilter {
    bits: Vec<u8>,
    num_bits: usize,
}

impl BloomFilter {
    /// Create a new bloom filter sized for `capacity` elements.
    ///
    /// Size: `ceil(10 * capacity / 8)` bytes.
    /// Uses k=7 hash functions for FPR ≈ 0.8% at capacity.
    pub fn new(capacity: usize) -> Self {
        let num_bits = BITS_PER_ELEMENT * capacity.max(1);
        let num_bytes = (num_bits + 7) / 8;
        Self {
            bits: vec![0; num_bytes],
            num_bits,
        }
    }

    /// Insert a form ID into the filter.
    pub fn insert(&mut self, id: &FormId) {
        let (h1, h2) = double_hash(id);
        for i in 0..NUM_HASHES {
            let bit = bit_index(h1, h2, i, self.num_bits);
            self.bits[bit / 8] |= 1 << (bit % 8);
        }
    }

    /// Check if a form ID might be in the filter.
    ///
    /// Returns `true` if the ID is possibly present (may be false positive),
    /// or `false` if the ID is definitely not present.
    pub fn contains(&self, id: &FormId) -> bool {
        let (h1, h2) = double_hash(id);
        for i in 0..NUM_HASHES {
            let bit = bit_index(h1, h2, i, self.num_bits);
            if (self.bits[bit / 8] >> (bit % 8)) & 1 == 0 {
                return false;
            }
        }
        true
    }

    /// Raw bytes of the filter (for serialization/transmission).
    pub fn as_bytes(&self) -> &[u8] {
        &self.bits
    }

    /// Reconstruct a bloom filter from raw bytes and the original capacity.
    pub fn from_bytes(bytes: Vec<u8>, capacity: usize) -> Self {
        let num_bits = BITS_PER_ELEMENT * capacity.max(1);
        Self {
            bits: bytes,
            num_bits,
        }
    }
}

/// Double hashing: extract two u64 values from a FormId (SHA-256 digest).
///
/// Uses the Kirsch-Mitzenmacker optimization: h_i(x) = h1 + i * h2.
/// h2 is forced odd to guarantee all k probes are distinct modulo m
/// when m is even.
fn double_hash(id: &FormId) -> (u64, u64) {
    let h1 = u64::from_le_bytes(id[0..8].try_into().unwrap());
    let h2 = u64::from_le_bytes(id[8..16].try_into().unwrap());
    (h1, h2 | 1)
}

/// Compute the bit index for the i-th hash function.
fn bit_index(h1: u64, h2: u64, i: u32, num_bits: usize) -> usize {
    (h1.wrapping_add((i as u64).wrapping_mul(h2)) % num_bits as u64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── FormId tests ───────────────────────────────────────────

    #[test]
    fn form_id_deterministic() {
        let form = "(given completed-auth)";
        assert_eq!(form_id(form), form_id(form));
    }

    #[test]
    fn form_id_different_forms_differ() {
        let id1 = form_id("(given completed-auth)");
        let id2 = form_id("(given completed-models)");
        assert_ne!(id1, id2);
    }

    #[test]
    fn form_id_whitespace_sensitive() {
        // Canonical form bytes are exact — whitespace matters.
        let id1 = form_id("(given completed-auth)");
        let id2 = form_id(" (given completed-auth)");
        assert_ne!(id1, id2);
    }

    #[test]
    fn form_id_is_32_bytes() {
        let id = form_id("(given completed-auth)");
        assert_eq!(id.len(), 32);
    }

    // ── BloomFilter basic tests ────────────────────────────────

    #[test]
    fn bloom_empty_contains_nothing() {
        let bf = BloomFilter::new(100);
        let id = form_id("(given completed-auth)");
        assert!(!bf.contains(&id));
    }

    #[test]
    fn bloom_insert_then_contains() {
        let mut bf = BloomFilter::new(100);
        let id = form_id("(given completed-auth)");

        bf.insert(&id);
        assert!(bf.contains(&id));
    }

    #[test]
    fn bloom_multiple_inserts() {
        let mut bf = BloomFilter::new(100);
        let ids: Vec<FormId> = (0..50)
            .map(|i| form_id(&format!("(given task-{i})")))
            .collect();

        for id in &ids {
            bf.insert(id);
        }
        for id in &ids {
            assert!(bf.contains(id));
        }
    }

    // ── No false negatives ─────────────────────────────────────

    #[test]
    fn bloom_no_false_negatives_at_capacity() {
        let capacity = 1000;
        let mut bf = BloomFilter::new(capacity);
        let ids: Vec<FormId> = (0..capacity)
            .map(|i| form_id(&format!("(given inserted-{i})")))
            .collect();

        for id in &ids {
            bf.insert(id);
        }
        for (i, id) in ids.iter().enumerate() {
            assert!(bf.contains(id), "False negative at index {i}");
        }
    }

    // ── False positive rate ────────────────────────────────────

    #[test]
    fn bloom_fpr_within_bound() {
        let capacity = 10_000;
        let mut bf = BloomFilter::new(capacity);

        // Insert exactly `capacity` elements.
        for i in 0..capacity {
            bf.insert(&form_id(&format!("(given inserted-{i})")));
        }

        // Test 100,000 non-inserted elements for false positives.
        let test_count = 100_000;
        let mut false_positives = 0;
        for i in 0..test_count {
            if bf.contains(&form_id(&format!("(given not-inserted-{i})"))) {
                false_positives += 1;
            }
        }

        let fpr = false_positives as f64 / test_count as f64;
        // Theoretical FPR ≈ 0.82% for m/n=10, k=7.
        // Allow up to 1.2% to account for statistical variance.
        assert!(
            fpr <= 0.012,
            "FPR {fpr:.4} ({false_positives}/{test_count}) exceeds 1.2% bound"
        );
    }

    // ── Size calculations ──────────────────────────────────────

    #[test]
    fn bloom_size_formula() {
        // ceil(10 * n / 8) bytes
        assert_eq!(BloomFilter::new(1).as_bytes().len(), 2); // ceil(10/8)
        assert_eq!(BloomFilter::new(100).as_bytes().len(), 125); // ceil(1000/8)
        assert_eq!(BloomFilter::new(10_000).as_bytes().len(), 12_500); // ceil(100000/8)
    }

    #[test]
    fn bloom_size_nfr_10k_under_15kb() {
        // NFR-007.2: bloom filter for 10,000 forms ≤ 15KB
        let bf = BloomFilter::new(10_000);
        assert!(
            bf.as_bytes().len() <= 15_000,
            "Bloom filter {} bytes exceeds 15KB for 10,000 forms",
            bf.as_bytes().len()
        );
    }

    // ── Serialization round-trip ───────────────────────────────

    #[test]
    fn bloom_roundtrip_bytes() {
        let mut bf = BloomFilter::new(100);
        let id1 = form_id("(given completed-auth)");
        let id2 = form_id("(given completed-models)");
        bf.insert(&id1);
        bf.insert(&id2);

        let restored = BloomFilter::from_bytes(bf.as_bytes().to_vec(), 100);
        assert!(restored.contains(&id1));
        assert!(restored.contains(&id2));
        assert!(!restored.contains(&form_id("(given not-inserted)")));
    }

    // ── Zero capacity ──────────────────────────────────────────

    #[test]
    fn bloom_zero_capacity() {
        // Zero capacity should not panic — treated as capacity=1.
        let mut bf = BloomFilter::new(0);
        let id = form_id("(given test)");
        bf.insert(&id);
        assert!(bf.contains(&id));
    }
}
