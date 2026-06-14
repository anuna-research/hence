// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! Set-union sync primitives: form identity, bloom filter, and sync protocol.
//!
//! Forms are identified by their SHA-256 content hash ([`FormId`]).
//! Bloom filters enable efficient delta detection during sync
//! without exchanging full hash sets.
//!
//! The sync protocol exchanges bloom filters and missing forms in at most
//! 2 round-trips, producing a merged replica containing the union of both
//! peers' form sets.
//!
//! Implements CON-007.1 (form identity, bloom filter, and set-union sync).

use sha2::{Digest, Sha256};
use std::collections::HashSet;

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

/// Maximum number of forms to send in a single sync message.
///
/// Prevents oversized messages when syncing large form sets (>1000 forms).
/// Forms beyond this limit are sent in subsequent sync rounds.
pub const SYNC_BATCH_SIZE: usize = 500;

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
        let num_bytes = num_bits.div_ceil(8);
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

// ── Sync protocol messages ────────────────────────────────────

/// Sync request: "here's what I have, what am I missing?"
///
/// Sent by the initiator in round-trip 1.
pub struct SyncRequest {
    /// Bloom filter of all form_ids the sender has.
    pub have: BloomFilter,
    /// Number of forms the sender has (for estimating divergence).
    pub count: u32,
}

/// Sync response: "here are the forms you're missing, and here's what I have."
///
/// Sent by the responder in round-trip 1.
pub struct SyncResponse {
    /// Forms the requester is missing (full SPL text).
    pub forms: Vec<String>,
    /// Bloom filter of all form_ids the responder has
    /// (including any just received — but in this protocol the responder
    /// hasn't received any yet, so this is the responder's own set).
    pub have: BloomFilter,
    /// Number of forms the responder has.
    pub count: u32,
}

/// Follow-up: "here are the forms you're missing."
///
/// Sent by the initiator in round-trip 2. After this, both peers are converged.
pub struct SyncFollowUp {
    /// Forms the responder is missing (full SPL text).
    pub forms: Vec<String>,
}

// ── Replica ───────────────────────────────────────────────────

/// In-memory replica of a plan's form set.
///
/// Stores forms with content-addressed deduplication (via [`FormId`]).
/// Supports the set-union sync protocol: building bloom filters,
/// finding missing forms, and merging received forms.
#[derive(Debug)]
pub struct Replica {
    /// Forms in insertion order, deduplicated by FormId.
    forms: Vec<String>,
    /// Set of known form IDs for O(1) dedup checks.
    known: HashSet<FormId>,
}

impl Replica {
    /// Create an empty replica.
    pub fn new() -> Self {
        Self {
            forms: Vec::new(),
            known: HashSet::new(),
        }
    }

    /// Append a form to the replica. Duplicate forms (same content hash) are ignored.
    ///
    /// Returns `true` if the form was new and added, `false` if it was a duplicate.
    pub fn append(&mut self, form: String) -> bool {
        let id = form_id(&form);
        if self.known.insert(id) {
            self.forms.push(form);
            true
        } else {
            false
        }
    }

    /// Number of forms in this replica.
    pub fn len(&self) -> usize {
        self.forms.len()
    }

    /// Whether this replica is empty.
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.forms.is_empty()
    }

    /// All forms in this replica (in insertion order).
    pub fn forms(&self) -> &[String] {
        &self.forms
    }

    /// Build a bloom filter of all form IDs in this replica.
    fn bloom(&self) -> BloomFilter {
        let capacity = self.forms.len().max(1);
        let mut bf = BloomFilter::new(capacity);
        for id in &self.known {
            bf.insert(id);
        }
        bf
    }

    /// Find forms in this replica that are probably missing from the peer,
    /// based on the peer's bloom filter.
    fn forms_missing_from(&self, peer_bloom: &BloomFilter) -> Vec<String> {
        self.forms
            .iter()
            .filter(|f| !peer_bloom.contains(&form_id(f)))
            .cloned()
            .collect()
    }

    /// Merge a set of forms received from a peer into this replica.
    /// Returns the number of new forms added.
    fn merge(&mut self, forms: Vec<String>) -> usize {
        let mut added = 0;
        for form in forms {
            if self.append(form) {
                added += 1;
            }
        }
        added
    }

    // ── Sync protocol roles ───────────────────────────────────

    /// Initiator step 1: build a [`SyncRequest`] to send to the responder.
    pub fn prepare_request(&self) -> SyncRequest {
        SyncRequest {
            have: self.bloom(),
            count: self.forms.len() as u32,
        }
    }

    /// Responder: handle an incoming [`SyncRequest`], returning a [`SyncResponse`].
    ///
    /// The responder identifies forms the initiator is missing (those not in
    /// the initiator's bloom filter) and includes its own bloom filter so the
    /// initiator can compute the reverse delta.
    ///
    /// Large form sets are batched: at most [`SYNC_BATCH_SIZE`] forms are sent
    /// per response to keep message sizes bounded.
    pub fn handle_request(&self, request: &SyncRequest) -> SyncResponse {
        let mut missing_for_initiator = self.forms_missing_from(&request.have);
        missing_for_initiator.truncate(SYNC_BATCH_SIZE);
        SyncResponse {
            forms: missing_for_initiator,
            have: self.bloom(),
            count: self.forms.len() as u32,
        }
    }

    /// Initiator step 2: handle the [`SyncResponse`], merge received forms,
    /// and produce a [`SyncFollowUp`] with forms the responder is missing.
    ///
    /// Large form sets are batched: at most [`SYNC_BATCH_SIZE`] forms are sent
    /// per follow-up to keep message sizes bounded.
    pub fn handle_response(&mut self, response: SyncResponse) -> SyncFollowUp {
        // Merge forms the responder sent us.
        self.merge(response.forms);
        // Find forms we have that the responder is missing.
        let mut missing_for_responder = self.forms_missing_from(&response.have);
        missing_for_responder.truncate(SYNC_BATCH_SIZE);
        SyncFollowUp {
            forms: missing_for_responder,
        }
    }

    /// Responder step 2: handle the [`SyncFollowUp`], merging the initiator's
    /// forms that we were missing.
    ///
    /// After this, both peers are converged.
    pub fn handle_follow_up(&mut self, follow_up: SyncFollowUp) {
        self.merge(follow_up.forms);
    }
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

    // ── Replica tests ─────────────────────────────────────────

    #[test]
    fn replica_append_deduplicates() {
        let mut r = Replica::new();
        assert!(r.append("(given completed-auth)".into()));
        assert!(!r.append("(given completed-auth)".into())); // duplicate
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn replica_append_distinct_forms() {
        let mut r = Replica::new();
        r.append("(given completed-auth)".into());
        r.append("(given completed-models)".into());
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn replica_empty() {
        let r = Replica::new();
        assert!(r.is_empty());
        assert_eq!(r.len(), 0);
        assert!(r.forms().is_empty());
    }

    #[test]
    fn replica_bloom_contains_all_forms() {
        let mut r = Replica::new();
        let forms: Vec<String> = (0..10).map(|i| format!("(given task-{i})")).collect();
        for f in &forms {
            r.append(f.clone());
        }
        let bloom = r.bloom();
        for f in &forms {
            assert!(bloom.contains(&form_id(f)));
        }
    }

    // ── Sync protocol tests (TEST-007.1) ──────────────────────

    /// TEST-007.1: Set-union sync correctness.
    ///
    /// Two peers A and B with overlapping forms merge to the union
    /// of their form sets. No forms are lost or duplicated.
    #[test]
    fn sync_two_peers_overlapping_forms() {
        // Setup: A has {f1, f2, f3}, B has {f2, f3, f4}.
        let mut a = Replica::new();
        a.append("(given completed-auth)".into()); // f1
        a.append("(given completed-models)".into()); // f2
        a.append("(given completed-api)".into()); // f3

        let mut b = Replica::new();
        b.append("(given completed-models)".into()); // f2
        b.append("(given completed-api)".into()); // f3
        b.append("(given completed-deploy)".into()); // f4

        // Round-trip 1: A sends SyncRequest to B.
        let request = a.prepare_request();
        assert_eq!(request.count, 3);

        // B handles request, sends SyncResponse.
        let response = b.handle_request(&request);
        // B should send f4 (the form A is missing).
        assert_eq!(response.forms.len(), 1);
        assert_eq!(response.forms[0], "(given completed-deploy)");
        assert_eq!(response.count, 3);

        // Round-trip 2: A handles response, sends SyncFollowUp.
        let follow_up = a.handle_response(response);
        // A should send f1 (the form B is missing).
        assert_eq!(follow_up.forms.len(), 1);
        assert_eq!(follow_up.forms[0], "(given completed-auth)");

        // B handles follow-up.
        b.handle_follow_up(follow_up);

        // Post-condition: both have the union {f1, f2, f3, f4}.
        assert_eq!(a.len(), 4);
        assert_eq!(b.len(), 4);

        // Same set of form IDs.
        let a_ids: HashSet<FormId> = a.forms().iter().map(|f| form_id(f)).collect();
        let b_ids: HashSet<FormId> = b.forms().iter().map(|f| form_id(f)).collect();
        assert_eq!(a_ids, b_ids);
    }

    #[test]
    fn sync_identical_replicas() {
        // Both peers have the same forms — no data should be exchanged.
        let mut a = Replica::new();
        a.append("(given completed-auth)".into());
        a.append("(given completed-models)".into());

        let mut b = Replica::new();
        b.append("(given completed-auth)".into());
        b.append("(given completed-models)".into());

        let request = a.prepare_request();
        let response = b.handle_request(&request);
        assert!(response.forms.is_empty());

        let follow_up = a.handle_response(response);
        assert!(follow_up.forms.is_empty());

        b.handle_follow_up(follow_up);

        assert_eq!(a.len(), 2);
        assert_eq!(b.len(), 2);
    }

    #[test]
    fn sync_disjoint_replicas() {
        // No overlap — each sends all its forms to the other.
        let mut a = Replica::new();
        a.append("(given completed-auth)".into());
        a.append("(given completed-models)".into());

        let mut b = Replica::new();
        b.append("(given completed-deploy)".into());
        b.append("(given completed-testing)".into());

        let request = a.prepare_request();
        let response = b.handle_request(&request);
        assert_eq!(response.forms.len(), 2); // B sends both its forms

        let follow_up = a.handle_response(response);
        assert_eq!(follow_up.forms.len(), 2); // A sends both its forms

        b.handle_follow_up(follow_up);

        assert_eq!(a.len(), 4);
        assert_eq!(b.len(), 4);

        let a_ids: HashSet<FormId> = a.forms().iter().map(|f| form_id(f)).collect();
        let b_ids: HashSet<FormId> = b.forms().iter().map(|f| form_id(f)).collect();
        assert_eq!(a_ids, b_ids);
    }

    #[test]
    fn sync_one_empty_replica() {
        // A has forms, B is empty — B gets everything, A gets nothing new.
        let mut a = Replica::new();
        a.append("(given completed-auth)".into());
        a.append("(given completed-models)".into());
        a.append("(given completed-api)".into());

        let mut b = Replica::new();

        let request = a.prepare_request();
        let response = b.handle_request(&request);
        assert!(response.forms.is_empty()); // B has nothing to offer

        let follow_up = a.handle_response(response);
        assert_eq!(follow_up.forms.len(), 3); // A sends all 3 to B

        b.handle_follow_up(follow_up);

        assert_eq!(a.len(), 3);
        assert_eq!(b.len(), 3);
    }

    #[test]
    fn sync_both_empty() {
        let mut a = Replica::new();
        let mut b = Replica::new();

        let request = a.prepare_request();
        let response = b.handle_request(&request);
        assert!(response.forms.is_empty());

        let follow_up = a.handle_response(response);
        assert!(follow_up.forms.is_empty());

        b.handle_follow_up(follow_up);

        assert!(a.is_empty());
        assert!(b.is_empty());
    }

    /// Concurrent offline appends by two agents produce a merged replica
    /// containing both agents' forms after sync.
    #[test]
    fn sync_concurrent_offline_appends() {
        // Both agents start with the same base.
        let base_forms = vec![
            "(given completed-auth)".to_string(),
            "(given completed-models)".to_string(),
        ];

        let mut a = Replica::new();
        let mut b = Replica::new();
        for f in &base_forms {
            a.append(f.clone());
            b.append(f.clone());
        }

        // Agents go offline and independently append different forms.
        a.append("(claims agent-a claims task-api)".into());
        a.append("(given started-api)".into());

        b.append("(claims agent-b claims task-deploy)".into());
        b.append("(given started-deploy)".into());

        assert_eq!(a.len(), 4);
        assert_eq!(b.len(), 4);

        // Reconnect and sync.
        let request = a.prepare_request();
        let response = b.handle_request(&request);
        let follow_up = a.handle_response(response);
        b.handle_follow_up(follow_up);

        // Both should have all 6 unique forms.
        assert_eq!(a.len(), 6);
        assert_eq!(b.len(), 6);

        let a_ids: HashSet<FormId> = a.forms().iter().map(|f| form_id(f)).collect();
        let b_ids: HashSet<FormId> = b.forms().iter().map(|f| form_id(f)).collect();
        assert_eq!(a_ids, b_ids);
    }

    /// Large replicas converge after at most 2 sync rounds.
    ///
    /// Bloom filter false positives may cause some forms to be missed in the
    /// first round (per CON-007.1 error model). A second sync round resolves
    /// any remaining differences.
    #[test]
    fn sync_large_replica_converges_in_two_rounds() {
        let mut a = Replica::new();
        let mut b = Replica::new();

        // Shared forms (500).
        for i in 0..500 {
            let f = format!("(given shared-{i})");
            a.append(f.clone());
            b.append(f);
        }
        // A-only forms (250).
        for i in 0..250 {
            a.append(format!("(given a-only-{i})"));
        }
        // B-only forms (250).
        for i in 0..250 {
            b.append(format!("(given b-only-{i})"));
        }

        assert_eq!(a.len(), 750);
        assert_eq!(b.len(), 750);

        // Round 1: may miss a few forms due to bloom FPR (~0.8%).
        let req1 = a.prepare_request();
        let resp1 = b.handle_request(&req1);
        let fu1 = a.handle_response(resp1);
        b.handle_follow_up(fu1);

        // Round 2: bloom filters are now rebuilt with the larger set,
        // so any false positives from round 1 are resolved.
        let req2 = a.prepare_request();
        let resp2 = b.handle_request(&req2);
        let fu2 = a.handle_response(resp2);
        b.handle_follow_up(fu2);

        // Both should have all 1000 unique forms after 2 rounds.
        assert_eq!(a.len(), 1000);
        assert_eq!(b.len(), 1000);

        let a_ids: HashSet<FormId> = a.forms().iter().map(|f| form_id(f)).collect();
        let b_ids: HashSet<FormId> = b.forms().iter().map(|f| form_id(f)).collect();
        assert_eq!(a_ids, b_ids);
    }

    /// Duplicate forms received during sync are not added twice.
    #[test]
    fn sync_deduplicates_received_forms() {
        let mut a = Replica::new();
        a.append("(given completed-auth)".into());

        let mut b = Replica::new();
        b.append("(given completed-auth)".into());
        b.append("(given completed-models)".into());

        let request = a.prepare_request();
        let response = b.handle_request(&request);
        // Even though B sends completed-models which A doesn't have,
        // completed-auth is correctly not sent (it's in A's bloom).
        let follow_up = a.handle_response(response);
        b.handle_follow_up(follow_up);

        assert_eq!(a.len(), 2);
        assert_eq!(b.len(), 2);
        // No duplicates in the forms list.
        let a_ids: HashSet<FormId> = a.forms().iter().map(|f| form_id(f)).collect();
        assert_eq!(a_ids.len(), a.len());
    }

    /// Multiple sequential syncs converge (idempotent after first sync).
    #[test]
    fn sync_idempotent_after_convergence() {
        let mut a = Replica::new();
        a.append("(given completed-auth)".into());

        let mut b = Replica::new();
        b.append("(given completed-models)".into());

        // First sync.
        let req = a.prepare_request();
        let resp = b.handle_request(&req);
        let fu = a.handle_response(resp);
        b.handle_follow_up(fu);

        assert_eq!(a.len(), 2);
        assert_eq!(b.len(), 2);

        // Second sync — no new data should transfer.
        let req2 = a.prepare_request();
        let resp2 = b.handle_request(&req2);
        assert!(resp2.forms.is_empty());
        let fu2 = a.handle_response(resp2);
        assert!(fu2.forms.is_empty());
        b.handle_follow_up(fu2);

        assert_eq!(a.len(), 2);
        assert_eq!(b.len(), 2);
    }

    // ── TEST-007.1: Sync + spindle reasoning equivalence ────

    /// TEST-007.1: After set-union sync of overlapping form sets, spindle
    /// derives identical conclusions on both replicas.
    ///
    /// Peer A has: shared forms + completion facts (auth is done).
    /// Peer B has: shared forms + assignment rules.
    /// After sync: both have all forms, and spindle reasons identically on both.
    #[test]
    fn sync_overlapping_forms_identical_reasoning() {
        use spindle_core::reason;

        // Shared forms: task definitions and readiness rules
        let shared = vec![
            "(given task-auth)",
            "(given task-models)",
            "(given no-deps-auth)",
            "(normally r-auth (and task-auth no-deps-auth) ready-auth)",
            "(given agent-coder-available)",
        ];

        // A has completion facts — auth is done, unlocking models
        let a_only = vec![
            "(given completed-auth)",
            "(normally r-models completed-auth ready-models)",
        ];

        // B has assignment rules — assigns auth to coder when ready
        let b_only = vec![
            "(normally assign-auth (and ready-auth agent-coder-available) assign-to-auth-coder)",
        ];

        let mut a = Replica::new();
        let mut b = Replica::new();

        for f in &shared {
            a.append(f.to_string());
            b.append(f.to_string());
        }
        for f in &a_only {
            a.append(f.to_string());
        }
        for f in &b_only {
            b.append(f.to_string());
        }

        // Pre-sync: A has 7 forms, B has 6 forms
        assert_eq!(a.len(), 7);
        assert_eq!(b.len(), 6);

        // Sync
        let req = a.prepare_request();
        let resp = b.handle_request(&req);
        let fu = a.handle_response(resp);
        b.handle_follow_up(fu);

        // Post-sync: both have all 8 unique forms
        assert_eq!(a.len(), 8);
        assert_eq!(b.len(), 8);

        // Reason over both replicas
        let a_text = a.forms().join("\n");
        let b_text = b.forms().join("\n");

        let a_theory = crate::plan::parse_spl_string(&a_text).unwrap();
        let b_theory = crate::plan::parse_spl_string(&b_text).unwrap();

        let a_conclusions = reason(&a_theory).unwrap();
        let b_conclusions = reason(&b_theory).unwrap();

        // Collect conclusions as comparable sets (name + polarity)
        let to_set =
            |conclusions: &[spindle_core::conclusion::Conclusion]| -> HashSet<(String, bool)> {
                conclusions
                    .iter()
                    .map(|c| {
                        let name = if c.literal.negation {
                            format!("~{}", c.literal.name())
                        } else {
                            c.literal.name().to_string()
                        };
                        (name, c.is_positive())
                    })
                    .collect()
            };

        let a_set = to_set(&a_conclusions);
        let b_set = to_set(&b_conclusions);
        assert_eq!(a_set, b_set, "Spindle conclusions differ after sync");

        // Verify specific conclusions that require merged knowledge:
        let positive_names: HashSet<&str> = a_conclusions
            .iter()
            .filter(|c| c.is_positive() && !c.literal.negation)
            .map(|c| c.literal.name())
            .collect();

        // ready-auth requires no-deps-auth + task-auth (shared)
        assert!(positive_names.contains("ready-auth"));
        // assign-to-auth-coder requires ready-auth (shared) + agent-coder-available (shared)
        // but the rule was only on B → both now have it
        assert!(positive_names.contains("assign-to-auth-coder"));
        // ready-models requires completed-auth (A-only) + rule (A-only)
        // → both now have it
        assert!(positive_names.contains("ready-models"));
        // completed-auth was a fact on A → both now have it
        assert!(positive_names.contains("completed-auth"));
    }

    /// TEST-007.1: Larger sync with superiority rules produces identical
    /// conclusions on both sides, including defeated conclusions.
    #[test]
    fn sync_with_superiority_identical_reasoning() {
        use spindle_core::reason;

        // Shared: basic task definitions
        let shared = vec![
            "(given task-deploy)",
            "(given agent-coder-available)",
            "(given agent-reviewer-available)",
        ];

        // A has the readiness rule and an assignment for coder
        let a_only = vec![
            "(given no-deps-deploy)",
            "(normally r-deploy (and task-deploy no-deps-deploy) ready-deploy)",
            "(normally assign-deploy-coder (and ready-deploy agent-coder-available) assign-to-deploy-coder)",
        ];

        // B has a competing assignment for reviewer with superiority
        let b_only = vec![
            "(normally assign-deploy-reviewer (and ready-deploy agent-reviewer-available) assign-to-deploy-reviewer)",
            "(prefer assign-deploy-reviewer assign-deploy-coder)",
        ];

        let mut a = Replica::new();
        let mut b = Replica::new();
        for f in &shared {
            a.append(f.to_string());
            b.append(f.to_string());
        }
        for f in &a_only {
            a.append(f.to_string());
        }
        for f in &b_only {
            b.append(f.to_string());
        }

        // Sync
        let req = a.prepare_request();
        let resp = b.handle_request(&req);
        let fu = a.handle_response(resp);
        b.handle_follow_up(fu);

        assert_eq!(a.len(), b.len());

        // Reason over both
        let a_theory = crate::plan::parse_spl_string(&a.forms().join("\n")).unwrap();
        let b_theory = crate::plan::parse_spl_string(&b.forms().join("\n")).unwrap();

        let a_conclusions = reason(&a_theory).unwrap();
        let b_conclusions = reason(&b_theory).unwrap();

        // Compare conclusion sets
        let to_set =
            |conclusions: &[spindle_core::conclusion::Conclusion]| -> HashSet<(String, bool)> {
                conclusions
                    .iter()
                    .map(|c| {
                        let name = if c.literal.negation {
                            format!("~{}", c.literal.name())
                        } else {
                            c.literal.name().to_string()
                        };
                        (name, c.is_positive())
                    })
                    .collect()
            };

        assert_eq!(
            to_set(&a_conclusions),
            to_set(&b_conclusions),
            "Conclusions with superiority differ after sync"
        );

        // Verify reviewer assignment wins via superiority
        let positive: HashSet<&str> = a_conclusions
            .iter()
            .filter(|c| c.is_positive() && !c.literal.negation)
            .map(|c| c.literal.name())
            .collect();
        assert!(positive.contains("assign-to-deploy-reviewer"));
    }

    /// TEST-007.1: Three-peer transitive sync convergence.
    ///
    /// A syncs with B, B syncs with C. After both syncs, all three
    /// peers derive identical conclusions.
    #[test]
    fn sync_three_peers_transitive_convergence() {
        use spindle_core::reason;

        let mut a = Replica::new();
        let mut b = Replica::new();
        let mut c = Replica::new();

        // Shared base
        let shared = [
            "(given task-api)",
            "(given task-db)",
            "(given agent-coder-available)",
        ];
        for f in &shared {
            a.append(f.to_string());
            b.append(f.to_string());
            c.append(f.to_string());
        }

        // Each peer contributes unique forms
        a.append("(given no-deps-api)".to_string());
        a.append("(normally r-api (and task-api no-deps-api) ready-api)".to_string());

        b.append("(given no-deps-db)".to_string());
        b.append("(normally r-db (and task-db no-deps-db) ready-db)".to_string());

        c.append(
            "(normally assign-api (and ready-api agent-coder-available) assign-to-api-coder)"
                .to_string(),
        );
        c.append(
            "(normally assign-db (and ready-db agent-coder-available) assign-to-db-coder)"
                .to_string(),
        );

        // A syncs with B
        let req_ab = a.prepare_request();
        let resp_ab = b.handle_request(&req_ab);
        let fu_ab = a.handle_response(resp_ab);
        b.handle_follow_up(fu_ab);

        // B syncs with C (B now has A's forms too)
        let req_bc = b.prepare_request();
        let resp_bc = c.handle_request(&req_bc);
        let fu_bc = b.handle_response(resp_bc);
        c.handle_follow_up(fu_bc);

        // A syncs with B again to get C's forms
        let req_ab2 = a.prepare_request();
        let resp_ab2 = b.handle_request(&req_ab2);
        let fu_ab2 = a.handle_response(resp_ab2);
        b.handle_follow_up(fu_ab2);

        // All three should be converged
        assert_eq!(a.len(), b.len());
        assert_eq!(b.len(), c.len());

        let reason_and_collect = |replica: &Replica| -> HashSet<(String, bool)> {
            let text = replica.forms().join("\n");
            let theory = crate::plan::parse_spl_string(&text).unwrap();
            let conclusions = reason(&theory).unwrap();
            conclusions
                .iter()
                .map(|c| {
                    let name = if c.literal.negation {
                        format!("~{}", c.literal.name())
                    } else {
                        c.literal.name().to_string()
                    };
                    (name, c.is_positive())
                })
                .collect()
        };

        let a_set = reason_and_collect(&a);
        let b_set = reason_and_collect(&b);
        let c_set = reason_and_collect(&c);

        assert_eq!(a_set, b_set, "A and B differ after transitive sync");
        assert_eq!(b_set, c_set, "B and C differ after transitive sync");
    }

    // ── NFR-007.1: Sync latency verification ──────────────────

    /// NFR-007.1: Sync protocol completes within latency bounds.
    ///
    /// Measures the in-process sync protocol time (excluding network RTT).
    /// The protocol itself must complete in < 10ms for reasonable form counts,
    /// leaving headroom for network latency (≤ 100ms p95 LAN, ≤ 2s p95 WAN).
    #[test]
    fn nfr_007_1_sync_protocol_latency() {
        let mut a = Replica::new();
        let mut b = Replica::new();

        // 500 shared + 250 each unique = typical medium workload
        for i in 0..500 {
            let f = format!("(given shared-{i})");
            a.append(f.clone());
            b.append(f);
        }
        for i in 0..250 {
            a.append(format!("(given a-only-{i})"));
        }
        for i in 0..250 {
            b.append(format!("(given b-only-{i})"));
        }

        let start = std::time::Instant::now();

        // Full 2-round sync
        let req = a.prepare_request();
        let resp = b.handle_request(&req);
        let fu = a.handle_response(resp);
        b.handle_follow_up(fu);

        let elapsed = start.elapsed();

        // Protocol processing should take < 50ms (release) or < 500ms (debug)
        let bound = if cfg!(debug_assertions) { 500 } else { 50 };
        assert!(
            elapsed.as_millis() < bound,
            "Sync protocol took {}ms, exceeds {}ms bound",
            elapsed.as_millis(),
            bound
        );
    }

    // ── NFR-007.2: Bandwidth efficiency ─────────────────────

    /// NFR-007.2: Single-form sync message ≤ 5KB.
    ///
    /// Verifies that syncing a single new form produces a wire message
    /// under 5KB, keeping per-operation bandwidth minimal.
    #[test]
    fn nfr_007_2_single_form_sync_under_5kb() {
        use crate::swarm::SyncWireRequest;

        let mut a = Replica::new();
        a.append("(given completed-auth)".into());

        let b = Replica::new();

        let request = a.prepare_request();
        let wire = SyncWireRequest::from_sync_request(&request);
        let serialized = serde_json::to_vec(&wire).unwrap();

        // Single-form sync request should be well under 5KB
        assert!(
            serialized.len() <= 5_000,
            "Single-form SyncRequest is {} bytes, exceeds 5KB",
            serialized.len()
        );

        // Also verify the response side
        let response = b.handle_request(&request);
        let wire_resp = crate::swarm::SyncWireResponse::from_sync_response(&response);
        let resp_serialized = serde_json::to_vec(&wire_resp).unwrap();

        assert!(
            resp_serialized.len() <= 5_000,
            "Single-form SyncResponse is {} bytes, exceeds 5KB",
            resp_serialized.len()
        );
    }

    // ── Sync batching tests ─────────────────────────────────

    /// Sync batching: large form sets are truncated to SYNC_BATCH_SIZE.
    #[test]
    fn sync_batching_truncates_large_sets() {
        let mut a = Replica::new();
        let b = Replica::new();

        // A has 1000 forms, B has none
        for i in 0..1000 {
            a.append(format!("(given form-{i})"));
        }

        let request = a.prepare_request();
        let response = b.handle_request(&request);
        // Response should have 0 forms (B has nothing for A)
        assert_eq!(response.forms.len(), 0);

        let follow_up = a.handle_response(response);
        // Follow-up should be batched to SYNC_BATCH_SIZE
        assert!(
            follow_up.forms.len() <= SYNC_BATCH_SIZE,
            "FollowUp has {} forms, exceeds batch size {}",
            follow_up.forms.len(),
            SYNC_BATCH_SIZE
        );
    }

    /// Large disjoint replicas converge after multiple sync rounds with batching.
    #[test]
    fn sync_batching_converges_with_multiple_rounds() {
        let mut a = Replica::new();
        let mut b = Replica::new();

        // Each has 800 unique forms
        for i in 0..800 {
            a.append(format!("(given a-form-{i})"));
        }
        for i in 0..800 {
            b.append(format!("(given b-form-{i})"));
        }

        // Multiple rounds needed due to batching
        for _ in 0..5 {
            let req = a.prepare_request();
            let resp = b.handle_request(&req);
            let fu = a.handle_response(resp);
            b.handle_follow_up(fu);

            if a.len() == 1600 && b.len() == 1600 {
                break;
            }
        }

        // Both should have all 1600 forms after enough rounds
        assert_eq!(a.len(), 1600);
        assert_eq!(b.len(), 1600);
    }

    /// Sync preserves insertion order within each replica's original forms,
    /// with received forms appended after.
    #[test]
    fn sync_preserves_insertion_order() {
        let mut a = Replica::new();
        a.append("(given first-a)".into());
        a.append("(given second-a)".into());

        let mut b = Replica::new();
        b.append("(given first-b)".into());
        b.append("(given second-b)".into());

        let req = a.prepare_request();
        let resp = b.handle_request(&req);
        let fu = a.handle_response(resp);
        b.handle_follow_up(fu);

        // A's original forms come first, then B's.
        assert_eq!(a.forms()[0], "(given first-a)");
        assert_eq!(a.forms()[1], "(given second-a)");
        // B's original forms come first, then A's.
        assert_eq!(b.forms()[0], "(given first-b)");
        assert_eq!(b.forms()[1], "(given second-b)");
    }
}
