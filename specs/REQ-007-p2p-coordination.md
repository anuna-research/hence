# REQ-007: Peer-to-Peer Plan Coordination

| Field | Value |
|-------|-------|
| **Document ID** | REQ-007 |
| **Title** | Peer-to-Peer Plan Coordination via libp2p and SPAKE2 |
| **Status** | Draft |
| **Date** | 2026-02-21 |
| **Depends on** | spindle-core (reasoning engine), REQ-004 (hence.run — superseded for new deployments) |
| **Supersedes** | REQ-004 (hence.run integration) for peer-to-peer deployments |
| **Repository** | `hence` (CLI) |

---

## Overview

Replace the centralized hence.run coordination server with a fully decentralized peer-to-peer architecture. Agents synchronize plan state via set-union sync over plain `.spl` files, discover and communicate through libp2p networking, and authenticate using SPAKE2 password-authenticated key exchange.

SPL plans are append-only by design — agents only ever add forms, never edit or delete them. This means sync is trivially a set-union: exchange the forms you have, keep everything. No CRDTs, no conflict resolution, no merge logic. Given the same set of forms, spindle derives the same conclusions regardless of ordering.

The result: agents coordinate by sharing a short passphrase. No hosted server, no accounts, no capability tokens. The passphrase is a first-class plan locator — it works everywhere a file path or URL works.

```bash
# Create from existing plan
$ hence cp plan.spl --p2p
sunset-piano-falcon-copper (47 forms uploaded)

# Use the passphrase exactly like a file path
$ hence next sunset-piano-falcon-copper
ready-auth, ready-models

$ hence complete sunset-piano-falcon-copper auth
completed auth (synced with 3 peers)

$ hence board sunset-piano-falcon-copper
$ hence spawn sunset-piano-falcon-copper --agent claude --task models
$ hence explain sunset-piano-falcon-copper ready-crud

# Join from another machine — same passphrase, same commands
$ hence next sunset-piano-falcon-copper
Joining plan... done (47 forms, 3 peers)
ready-models
```

hence.run (REQ-004) remains available as a managed alternative. The CLI detects the coordination mode from the plan locator:

| Locator | Mode | Mechanism |
|---------|------|-----------|
| `plan.spl` | Local file | File I/O + flock (existing) |
| `https://hence.run/p/{token}` | Centralized | hence.run API (REQ-004) |
| `sunset-piano-falcon-copper` | P2P | Set-union sync + libp2p + SPAKE2 |
| `hence://sunset-piano-falcon-copper?bootstrap=...` | P2P + hints | URI with bootstrap node addresses |

The passphrase is the canonical handle for a P2P plan. There is no separate binary file to manage — the CLI stores replicas as plain `.spl` files internally (`~/.local/share/hence/replicas/`) and resolves the passphrase transparently. The `hence://` URI form extends the passphrase with optional metadata (bootstrap hints, plan name) for sharing in digital channels.

---

## Implementation Status

| Component | Status | Location |
|-----------|--------|----------|
| Set-union sync protocol | PENDING | — |
| Form identity and deduplication | PENDING | — |
| Plan locator parser (`hence://` URI) | PENDING | — |
| Plan locator detection (CLI dispatch) | PENDING | — |
| Local replica storage (`.spl` files) | PENDING | — |
| `hence cp --p2p` / `hence cp` P2P ↔ local | PENDING | — |
| libp2p swarm integration | PENDING | — |
| Per-command sync lifecycle | PENDING | — |
| SPAKE2 authentication | PENDING | — |
| Implicit join on first passphrase use | PENDING | — |
| Peer discovery (mDNS + Kademlia) | PENDING | — |
| Gossipsub change notifications | PENDING | — |
| Plan encryption at rest | PENDING | — |
| Bootstrap hint support in URI | PENDING | — |
| `hence ls` P2P plan listing | PENDING | — |
| `hence forget` | PENDING | — |

---

## Motivation

### Problems with Centralized Coordination (hence.run)

1. **Infrastructure dependency.** hence.run must be hosted, monitored, and paid for. Users who self-host need Cloudflare Workers + Durable Objects or equivalent infrastructure.

2. **Single point of failure.** If hence.run is unreachable, agents cannot coordinate across machines. There is no offline-first capability for remote plans (REQ-004 explicitly defers this).

3. **Trust assumption.** The server holds all plan data in cleartext. Capability tokens authenticate access, but the server operator can read every plan.

4. **Latency.** Every mutation round-trips through the server. Agents on the same LAN still route through a remote endpoint.

### Properties of the P2P Alternative

1. **Zero infrastructure.** Agents form a mesh. No server to deploy.

2. **Offline-first.** Each agent holds a full local replica. Work continues disconnected; state merges on reconnect via set-union.

3. **End-to-end encrypted.** The SPAKE2-derived key encrypts all plan data. No intermediary sees cleartext.

4. **LAN-optimal.** mDNS discovers local peers automatically. Same-network agents sync with sub-millisecond latency.

5. **Append-only semantics preserved.** SPL plans are append-only by design. Set-union sync preserves this — concurrent appends merge trivially without conflict because the union of two sets of forms is always well-defined.

### Why Not a CRDT?

SPL plans are append-only: agents add forms, never edit or delete them. Each form has a unique identity (its content hash + author signature). Given the same set of forms, spindle derives the same conclusions regardless of ordering.

This means sync is just set-union: each peer tells the other which forms it has, and they exchange the missing ones. No operational transforms, no vector clocks, no causal ordering. A CRDT like Automerge would add ~2MB of dependency for conflict resolution capabilities that an append-only log simply does not need.

The entire sync protocol is ~200 lines of Rust: hash each form, exchange hash sets, transfer missing forms.

---

## Architecture

### Component Stack

```
┌─────────────────────────────────────────────────────────────┐
│                      Agent Process                           │
│                                                              │
│  ┌──────────┐    ┌──────────┐    ┌────────────────────────┐ │
│  │ hence    │───►│ spindle  │───►│ Local replica           │ │
│  │ CLI      │    │ reasoner │    │ (plain .spl file)       │ │
│  │          │◄───│          │◄───│                         │ │
│  └──────────┘    └──────────┘    └───────────┬─────────────┘ │
│                                              │               │
│                                   ┌──────────▼────────────┐ │
│                                   │  libp2p Swarm         │ │
│                                   │                       │ │
│                                   │  Behaviours:          │ │
│                                   │  ├─ form-sync         │ │
│                                   │  │  (request-response)│ │
│                                   │  ├─ gossipsub         │ │
│                                   │  │  (change notify)   │ │
│                                   │  ├─ mdns              │ │
│                                   │  │  (LAN discovery)   │ │
│                                   │  ├─ kademlia          │ │
│                                   │  │  (WAN discovery)   │ │
│                                   │  └─ identify          │ │
│                                   │     (peer metadata)   │ │
│                                   └──────────┬────────────┘ │
│                                              │               │
└──────────────────────────────────────────────┼───────────────┘
                                               │
                              ┌────────────────┼──────────────┐
                              │                │               │
                       ┌──────▼──────┐  ┌──────▼──────┐  ┌────▼────┐
                       │ QUIC        │  │ TCP         │  │ WebRTC  │
                       │ (preferred) │  │ (fallback)  │  │ (future)│
                       └─────────────┘  └─────────────┘  └─────────┘
```

### Plan Locator Resolution

The CLI resolves the first argument to a plan locator type using pattern matching. This is the same dispatch mechanism as REQ-004 (URL detection), extended with passphrase detection:

```
Input argument
      │
      ├─ Starts with hence:// ──► P2P URI (parse passphrase + params)
      │
      ├─ Matches /^[a-z]+-[a-z]+-[a-z]+-[a-z]+$/ (all 4 words in BIP-39 list) ──► P2P passphrase
      │     1. Look up ~/.config/hence/plans.json for cached credentials
      │     2. If found: load local replica, sync with peers
      │     3. If not found: first-time join (SPAKE2 handshake)
      │
      ├─ Starts with http:// or https:// ──► hence.run URL (REQ-004)
      │
      ├─ File exists on disk ──► Local file (existing)
      │
      └─ None of the above ──► Error: "Not a valid plan locator"
```

**Local replica storage:**

When a passphrase is used for the first time, the CLI creates a local replica and caches credentials:

```
~/.config/hence/
├── identity.json          # Ed25519 keypair (existing)
└── plans.json             # Plan registry (extended)

~/.local/share/hence/
└── replicas/
    └── {plan_id}.spl      # Encrypted local SPL replica
```

`plans.json` maps passphrases to plan metadata:

```json
{
  "sunset-piano-falcon-copper": {
    "discovery_id": "a1b2c3d4e5f6...",
    "joined_at": "2026-02-21T10:00:00Z",
    "replica_path": "~/.local/share/hence/replicas/a1b2c3d4.spl",
    "last_synced": "2026-02-21T14:32:00Z",
    "peers_seen": 3,
    "bootstrap": ["node1.example.com:4001"]
  }
}
```

The `discovery_id` is cached to avoid re-running Argon2id on every invocation. It is derived deterministically from the passphrase, so losing it is recoverable (~300ms re-derivation).

The passphrase itself is sufficient to re-derive all cryptographic keys (via SPAKE2 with any peer), so no SPAKE2 key material is stored on disk. The encrypted replica can only be decrypted by re-running SPAKE2 or by caching the derived key in the OS keychain (optional, future).

### Sync Lifecycle

Different command types have different sync strategies, optimized for responsiveness:

```
Read command (hence next sunset-piano-falcon-copper):

  1. Resolve passphrase → local replica path          instant
  2. Start swarm, begin peer sync                     async (background)
  3. Wait for sync, bounded                           ≤ 2 seconds
  4. Run spindle against local replica                 instant
  5. Output results
  6. If synced: "(synced with 3 peers)"
     If timed out: "(warning: using cached state from 2m ago)"
     If first use: full join, no timeout
  7. Stop swarm

Write command (hence complete sunset-piano-falcon-copper auth):

  1. Resolve passphrase → local replica path          instant
  2. Mutate local replica immediately                  instant (never fails)
  3. Start swarm, push change to peers                async
  4. Wait for at least one peer to acknowledge         ≤ 5 seconds
  5. Output "completed auth"
  6. If propagated: "(synced with 3 peers)"
     If no peers: "(warning: saved locally, will sync when peers available)"
  7. Stop swarm

Long-running (hence watch sunset-piano-falcon-copper --spawn):

  1. Resolve passphrase → local replica path
  2. Start swarm, keep running for entire session
  3. Continuous bidirectional sync in background
  4. Re-reason after each incoming sync
  5. Stop swarm on Ctrl+C / process exit
```

**Key invariant:** Write commands never fail due to network issues. The local replica is the source of truth. Sync is best-effort, convergent, and eventually consistent.

### Data Flow: Appending a Form

```
Agent A: hence complete sunset-piano-falcon-copper auth

  1. CLI creates SPL form: (claims agent:A :at "..." (given completed-auth))

  2. Form gets a unique identity:
     form_id = SHA-256(form_text)

  3. Append form to local .spl replica

  4. Gossipsub broadcast on topic plan/{discovery_id}:
     "peer A has new forms" (with bloom filter of form_ids)

  5. Peers B, C receive notification, initiate set-union sync:
     B sends: "I have these form_ids: [hash1, hash2, ...]"
     A replies: "You're missing these forms: [(form3_text), (form4_text)]"

  6. B, C append received forms to their local replicas.
     Spindle re-reasons. ready-crud becomes derivable.
```

### Data Flow: Joining a Plan

```
Agent B: hence next sunset-piano-falcon-copper  (first use)

  1. CLI splits passphrase:
     nameplate = "sunset-piano"
     password  = "falcon-copper"

  2. CLI derives discovery_id:
     disc_id = Argon2id("sunset-piano", salt="hence-discover-v1")

  3. libp2p discovers peers:
     - mDNS: check local network for hence/plan/{disc_id} advertisers
     - Kademlia: query DHT for disc_id provider records

  4. Connect to discovered peer A.

  5. SPAKE2 handshake over raw libp2p stream:
     B ──── spake2_msg (33 bytes) ────► A
     B ◄─── spake2_msg (33 bytes) ───── A
     Both derive: shared_secret

  6. Derive plan keys:
     keys = HKDF(shared_secret, salt="hence-plan-v1", info=disc_id)

  7. Authenticate: exchange HMAC of known nonce using keys.auth_token.
     Mismatch → wrong passphrase → disconnect.

  8. Set-union sync (encrypted with keys.enc_key):
     B: "I have 0 forms"
     A: "Here are all 47 forms: [...]"
     B writes forms to local .spl replica

  9. B is now a full peer. Subscribes to gossipsub topic.
     $ hence next sunset-piano-falcon-copper
     → ready-auth, ready-models
```

### Form Identity

Each form in a plan has a unique identity derived from its content. This is what makes set-union sync work — peers can efficiently determine which forms the other is missing.

```
Form: (claims agent:ed25519:abc12345 :at "2026-02-21T10:00:00Z" (given completed-auth))

form_id = SHA-256(canonical_form_bytes)   →  32 bytes

Uniqueness guarantee:
  - Agent identity (ed25519 public key prefix) is included in claims
  - Timestamp (:at) distinguishes otherwise-identical forms
  - For non-claims forms (rules, givens), content uniqueness suffices
```

Forms are compared by `form_id` for sync purposes. Two peers with the same set of `form_id`s are converged. The sync protocol transfers full form text only for missing `form_id`s.

---

## User Profiles

### Solo Developer with Multiple Agents

```
Role: Individual developer running 2-5 agents on a single machine or LAN
Goals: Coordinate agents without external services
Constraints: May be offline, behind NAT, or on restricted network
Daily workflow:
  1. Create plan: hence cp plan.spl --p2p → sunset-piano-falcon-copper
  2. Spawn agents: hence spawn sunset-piano-falcon-copper --agent claude --task auth
  3. Monitor: hence board sunset-piano-falcon-copper
  4. All coordination happens locally via mDNS
```

### Distributed Team

```
Role: Team of 2-10 developers running agents across machines on the internet
Goals: Coordinate without deploying hence.run infrastructure
Constraints: Agents behind NAT, different networks, intermittent connectivity
Daily workflow:
  1. Lead creates plan: hence cp plan.spl --p2p → shares passphrase via Slack/Signal
  2. Team members use passphrase directly: hence next sunset-piano-falcon-copper
  3. Agents discover each other via Kademlia DHT
  4. Work offline, sync when connected
  5. All plan data is end-to-end encrypted
```

### Air-Gapped / Private Network

```
Role: Organization with strict network policies
Goals: Agent coordination without any external network access
Constraints: No internet, no cloud services, internal network only
Daily workflow:
  1. Create plan: hence cp plan.spl --p2p → copper-window-bright-delta
  2. Agents use passphrase: hence next copper-window-bright-delta
  3. Agents discover via mDNS (zero configuration)
  4. All traffic stays on LAN
  5. No DNS, no STUN/TURN, no bootstrap nodes needed
```

---

## Requirements

### REQ-007.1: Set-Union Sync Protocol

The system SHALL synchronize plan state between peers using a set-union protocol over form identities (content hashes), such that concurrent appends by multiple agents merge by taking the union of all forms.

**Sync protocol:**

```
Initiator (I)                              Responder (R)
─────────────────────────────────────────────────────────

1. I computes: my_ids = { SHA-256(form) for form in my_replica }

2. I sends: SyncRequest { have: bloom_filter(my_ids), count: |my_ids| }

3. R computes: missing_for_I = { form ∈ R.replica | form_id ∉ I.bloom }
               R also checks: any R.form_ids not in I's bloom? → send those forms
               R sends: SyncResponse {
                 forms: [form_text, ...],       // forms I is missing
                 have: bloom_filter(R.form_ids), // so I can send forms R is missing
                 count: |R.form_ids|
               }

4. I appends received forms to local replica.
   I computes: missing_for_R = { form ∈ I.replica | form_id ∉ R.bloom }
   I sends: SyncFollowUp { forms: [form_text, ...] }

5. Both peers are converged (have the same set of forms).
```

For plans with many forms, the bloom filter avoids transferring the full hash set. False positives in the bloom filter cause a form to be skipped; a follow-up round resolves this. In practice, one round-trip suffices for small deltas (the common case).

**Acceptance Criteria:**

- [ ] Each SPL form is identified by `SHA-256(canonical_form_bytes)` — a 32-byte content hash
- [ ] Concurrent appends by two offline agents produce a merged replica containing both forms after sync
- [ ] The merged set is deterministic: given the same set of forms, all peers produce the same replica (modulo ordering, which spindle does not depend on)
- [ ] Sync of a single new form transfers only that form's text, not the entire replica
- [ ] Bloom filter false positive rate is ≤ 1% for plans with up to 10,000 forms
- [ ] The sync protocol completes in at most 2 round-trips for any delta size

**Trace:** TEST-007.1, CON-007.1

### REQ-007.2: libp2p Networking

The system SHALL use libp2p for all peer-to-peer communication, with a composable transport stack and pluggable protocol behaviours.

**Required behaviours:**

| Behaviour | Protocol | Purpose |
|-----------|----------|---------|
| `form-sync` | `/hence/sync/1.0.0` | Point-to-point set-union sync |
| `gossipsub` | standard | Broadcast "I have new forms" notifications |
| `mdns` | standard | LAN peer discovery (zero-config) |
| `kademlia` | standard | WAN peer discovery via DHT |
| `identify` | standard | Exchange peer metadata (hence version, plan IDs) |

**Required transports:**

| Transport | Priority | Use Case |
|-----------|----------|----------|
| QUIC | Primary | Encrypted, multiplexed, NAT-friendly |
| TCP + Noise + Yamux | Fallback | Broad compatibility |

**Acceptance Criteria:**

- [ ] Agents on the same LAN discover each other via mDNS within 5 seconds
- [ ] Agents on different networks discover each other via Kademlia DHT within 30 seconds (given at least one bootstrap node is reachable)
- [ ] Sync completes over QUIC by default; falls back to TCP if QUIC is unavailable
- [ ] Multiple plans can be coordinated simultaneously on a single swarm (multiplexed by plan ID on gossipsub topics)
- [ ] The swarm runs on a background async runtime; CLI commands are synchronous callers

**Trace:** TEST-007.2, CON-007.2, ADR-007.2

### REQ-007.3: SPAKE2 Plan Authentication and Discovery

The system SHALL use a single passphrase for both **peer discovery** and **authentication**, with the passphrase split into two halves serving distinct security roles. The passphrase is the only input needed to locate, join, and sync a plan.

**Passphrase format:**

```
{nameplate-word}-{nameplate-word}-{password-word}-{password-word}
 \_____________  ______________/  \____________  _____________/
               \/                              \/
         nameplate half                  password half
      (public, for discovery)        (secret, for SPAKE2)

Examples: sunset-piano-falcon-copper, forest-river-amber-clock
```

Words are drawn from the BIP-39 English wordlist (2048 words, 11 bits each). Total entropy: 44 bits.

The passphrase is split at the midpoint into two halves with distinct security properties:

| Half | Words | Bits | Role | Network exposure |
|------|-------|------|------|------------------|
| Nameplate | first 2 | 22 | Peer discovery (mDNS, Kademlia) | Hashed and published — brute-forceable |
| Password | last 2 | 22 | SPAKE2 key exchange | **Never touches the network in any form** |

**Why this split is safe** (informed by [magic-wormhole's security analysis](https://magic-wormhole.readthedocs.io/en/latest/attacks.html)):

- **Brute-forcing the nameplate half reveals plan membership, not plan content.** An attacker who cracks the Argon2id hash learns which plan you participate in — equivalent to seeing the plan name. They cannot decrypt, read, or modify the plan.
- **The password half is protected by SPAKE2's online-only guarantee.** Even knowing the nameplate half, an attacker must guess the password half via interactive SPAKE2 runs (one guess per connection to a real peer). At 22 bits, this requires ~4M online attempts — detectable and rate-limitable.
- **Unlike magic-wormhole, plans are long-lived, so we need a network-layer defense.** Peers SHALL rate-limit SPAKE2 attempts: max 10 per minute per source PeerId. At 10/min, brute-forcing 2^22 candidates takes ~290 days.

**Key derivation (split):**

```
passphrase: "sunset-piano-falcon-copper"
                 │
    ┌────────────┴────────────┐
    │                         │
    ▼                         ▼
nameplate half:            password half:
"sunset-piano"             (used inside SPAKE2 only —
    │                       the full 4-word passphrase
    │                       is the SPAKE2 input)
    │
    ▼
Argon2id("sunset-piano", salt="hence-discover-v1", t=3, m=64MB)
    │
    ▼
discovery_id (32 bytes)
    │
    ├──► mDNS: _hence._udp TXT=disc:{hex(id[..8])}
    └──► Kademlia: provider key = id

                        SPAKE2("sunset-piano-falcon-copper")
                             │
                        shared_secret (32 bytes)
                             │
                  HKDF(shared_secret, salt="hence-plan-v1", info=discovery_id)
                             │
                   ┌─────────┼─────────┐
                   ▼         ▼         ▼
                enc_key   mac_key   auth_token
                (32B)     (32B)     (32B)
```

**Key points:**

- The `discovery_id` is derived from the **nameplate half only** (first 2 words). Brute-forcing it reveals plan membership but not encryption keys.
- SPAKE2 uses the **full 4-word passphrase**. The password half (last 2 words) provides additional entropy that never appears on the network.
- `enc_key`: XChaCha20-Poly1305 encryption of sync messages and replica-at-rest
- `mac_key`: HMAC-SHA256 for authenticating gossipsub broadcast messages
- `auth_token`: Post-SPAKE2 confirmation step
- `discovery_id` serves as the plan identifier in gossipsub topics and local storage

**Acceptance Criteria:**

- [ ] `hence cp plan.spl --p2p` generates a random 4-word passphrase (2 nameplate + 2 password) and prints it to stdout
- [ ] The `discovery_id` is derived from the **first 2 words only** using Argon2id with fixed parameters
- [ ] The full 4-word passphrase is used as the SPAKE2 input — the password half never appears on the network
- [ ] Peers advertising a plan publish their `discovery_id` on mDNS and/or Kademlia
- [ ] A joining agent computes the same `discovery_id` from the first 2 words, discovers peers, and completes SPAKE2 within 10 seconds on LAN
- [ ] A peer presenting the wrong passphrase fails SPAKE2 confirmation — no plan data is exchanged
- [ ] All sync traffic is encrypted with the derived `enc_key`
- [ ] All gossipsub messages are authenticated with the derived `mac_key`
- [ ] SPAKE2 attempts are rate-limited to ≤ 10 per minute per source PeerId
- [ ] Argon2id computation takes ≤ 500ms on a modern laptop (single-core)

**Trace:** TEST-007.3, TEST-007.4, CON-007.3, ADR-007.3, ADR-007.6

### REQ-007.4: Peer Identity Unification

The system SHALL unify libp2p PeerId with hence's existing Ed25519 agent identity, such that a single keypair serves both purposes.

```
~/.config/hence/identity.json (existing)
  │
  ├─ Ed25519 private key ──► libp2p::identity::Keypair
  │                               │
  │                          PeerId = hash(public_key)
  │
  └─ Ed25519 public key  ──► (claims agent:{public_key_prefix} ...)
```

**Acceptance Criteria:**

- [ ] If `~/.config/hence/identity.json` exists, the CLI reuses that keypair for libp2p
- [ ] If no identity exists, the CLI generates one and stores it (same as current behavior)
- [ ] `hence whoami` displays both the Ed25519 public key prefix and the derived PeerId
- [ ] SPL `(claims agent:X ...)` forms use the same identity as the libp2p PeerId

**Trace:** TEST-007.4

### REQ-007.5: Offline Operation and Reconnection

The system SHALL allow agents to operate fully offline against their local `.spl` replica, queuing mutations for sync on reconnection.

**Acceptance Criteria:**

- [ ] All read commands (`next`, `board`, `explain`, `status`, `assign`) work against the local `.spl` replica with no network connectivity
- [ ] All write commands (`complete`, `claim`, `block`, `assert`) mutate the local replica immediately and succeed offline
- [ ] On reconnection, accumulated changes sync automatically via the set-union protocol
- [ ] Concurrent offline edits by multiple agents merge without data loss (union of form sets)
- [ ] Spindle reasoning after merge produces conclusions consistent with the merged form set

**Trace:** TEST-007.5

### REQ-007.6: CLI Integration

The system SHALL accept a SPAKE2 passphrase anywhere a plan file path or hence.run URL is accepted today. The passphrase is a first-class plan locator — not a join token that produces a separate file handle.

**Passphrase as plan locator (works with all existing commands):**

```bash
# All of these work — the passphrase IS the plan reference
hence next sunset-piano-falcon-copper
hence complete sunset-piano-falcon-copper auth
hence claim sunset-piano-falcon-copper models
hence board sunset-piano-falcon-copper
hence status sunset-piano-falcon-copper
hence explain sunset-piano-falcon-copper ready-crud
hence assign sunset-piano-falcon-copper
hence what-if sunset-piano-falcon-copper '(given completed-auth)'
hence spawn sunset-piano-falcon-copper --agent claude --task auth
hence watch sunset-piano-falcon-copper --spawn --agent claude
```

**First use of a passphrase triggers automatic join:**

```bash
# First time using this passphrase on this machine
$ hence next sunset-piano-falcon-copper
Joining plan... done (47 forms, 3 peers)
ready-auth, ready-models

# Subsequent uses are instant (cached replica + sync)
$ hence next sunset-piano-falcon-copper
ready-auth, ready-models (synced with 3 peers)
```

No separate `hence join` step is required. The CLI detects that the passphrase is unknown, discovers peers, runs the SPAKE2 handshake, syncs the full form set, caches the replica, and then executes the requested command. Subsequent invocations resolve the passphrase from the local cache and sync incrementally.

**`hence cp` — copy between local files and P2P plans:**

Mirrors the hence.run `hence cp` ergonomics from REQ-004:

```bash
# Local SPL → new P2P plan
hence cp plan.spl --p2p
# → sunset-piano-falcon-copper (47 forms)

# Local SPL → existing P2P plan (append new forms)
hence cp extra-rules.spl sunset-piano-falcon-copper
# → Appended 12 forms to sunset-piano-falcon-copper (synced with 3 peers)

# P2P plan → local SPL (snapshot/export)
hence cp sunset-piano-falcon-copper plan.spl
# → Exported 59 forms to plan.spl

# P2P plan → P2P plan (fork)
hence cp sunset-piano-falcon-copper --p2p
# → morning-cloud-gentle-spark (59 forms, new plan)
```

**`hence new --p2p` — create empty P2P plan:**

```bash
hence new --p2p
# → sunset-piano-falcon-copper (empty plan)

hence new --p2p plan.spl
# → sunset-piano-falcon-copper (47 forms from plan.spl)
```

**`hence ls` — list all known plans:**

```bash
$ hence ls
TYPE   LOCATOR                           FORMS  PEERS  LAST SYNCED
local  plan.spl                          47     —      —
p2p    sunset-piano-falcon-copper             59     3      2m ago
p2p    morning-cloud-gentle-spark             12     0      1h ago (offline)
remote https://hence.run/p/abc123...     47     —      —
```

**`hence forget` — remove a cached P2P plan:**

```bash
hence forget sunset-piano-falcon-copper
# → Removed local replica and cached credentials
```

**Acceptance Criteria:**

- [ ] The passphrase pattern (`[a-z]+-[a-z]+-[a-z]+-[a-z]+` (4 words from the BIP-39 wordlist)) is detected and routed to the P2P backend in all commands that accept a plan path
- [ ] First use of an unknown passphrase triggers automatic peer discovery, SPAKE2 handshake, and full form set sync before executing the requested command
- [ ] Subsequent uses of a known passphrase resolve from cache and sync incrementally (bounded wait per Sync Lifecycle)
- [ ] `hence cp plan.spl --p2p` creates a new P2P plan and prints the passphrase
- [ ] `hence cp plan.spl {passphrase}` appends forms from the local file to the existing P2P plan
- [ ] `hence cp {passphrase} plan.spl` exports the P2P plan to a local SPL file
- [ ] `hence ls` lists P2P plans alongside local files and hence.run URLs
- [ ] `hence forget {passphrase}` removes the local replica and cached credentials
- [ ] `Ctrl+C` or process exit cleanly shuts down the swarm and persists the latest replica state

**Trace:** TEST-007.6, TEST-007.9, CON-007.4

### REQ-007.7: Encrypted Replica Storage

The system SHALL encrypt `.spl` replica files at rest using the plan key derived from the SPAKE2 passphrase.

**File format:**

```
.spl replica (encrypted at rest):
┌────────────────────────────────┐
│ Magic bytes: "HENCE\x01"  (6B)│
│ Discovery ID (32B)             │
│ Nonce (24B, XChaCha20-Poly1305)│
│ Encrypted SPL text bytes       │
│ Auth tag (16B)                 │
└────────────────────────────────┘
```

The encrypted file contains the full SPL text (all forms, one per line). On load, it is decrypted to plain text and parsed by spindle. On save, the current form set is serialized as text and encrypted.

**Acceptance Criteria:**

- [ ] Replica files are encrypted at rest; reading them without the passphrase yields no plan content
- [ ] The encryption key is cached in memory during CLI execution (derived from SPAKE2 on first join, re-derived from cached credentials on subsequent uses)
- [ ] `hence forget {passphrase}` removes the encrypted replica and all cached key material
- [ ] The encryption scheme is XChaCha20-Poly1305 (AEAD) with the derived `enc_key`

**Trace:** TEST-007.7

### REQ-007.8: Plan Locator Resolution and URI Scheme

The system SHALL define a `hence://` URI scheme for P2P plan identifiers and accept both the full URI and the bare passphrase as plan locators.

**URI format:**

```
hence://{passphrase}[?bootstrap={host:port}[&bootstrap={host:port}]][&name={plan-name}]

Examples:
  hence://sunset-piano-falcon-copper
  hence://sunset-piano-falcon-copper?bootstrap=node1.example.com:4001
  hence://sunset-piano-falcon-copper?bootstrap=10.0.0.5:4001&bootstrap=10.0.1.3:4001
  hence://sunset-piano-falcon-copper?bootstrap=node1.example.com:4001&name=auth-refactor
```

| Component | Required | Purpose |
|-----------|----------|---------|
| `hence://` | Yes (in URI form) | Scheme identifier, unambiguous plan locator |
| `{passphrase}` | Yes | SPAKE2 passphrase (`[a-z]+-[a-z]+-[a-z]+-[a-z]+` (4 words from the BIP-39 wordlist)) |
| `bootstrap` | No | Peer address hints for WAN discovery (repeatable) |
| `name` | No | Human-readable plan name (display only) |

**Both forms work interchangeably as the first argument to any command:**

```bash
# Bare passphrase — optimized for voice, whiteboard, conversation
hence next sunset-piano-falcon-copper

# Full URI — optimized for chat, email, QR code, documentation
hence next "hence://sunset-piano-falcon-copper?bootstrap=node1.example.com:4001"

# Identical behavior. The URI is a superset of the bare passphrase.
```

The bare passphrase is syntactic sugar for `hence://{passphrase}`. When no bootstrap hints are provided, the CLI relies on mDNS (LAN) and Kademlia DHT (WAN) for peer discovery. When bootstrap hints are present, the CLI connects to those addresses first, accelerating initial sync for WAN deployments.

**`hence cp --p2p` output includes the URI:**

```bash
$ hence cp plan.spl --p2p
sunset-piano-falcon-copper

# With bootstrap hint
$ hence cp plan.spl --p2p --bootstrap node1.example.com:4001
sunset-piano-falcon-copper
URI: hence://sunset-piano-falcon-copper?bootstrap=node1.example.com:4001
```

**Acceptance Criteria:**

- [ ] `hence://` URI scheme is parsed correctly, extracting passphrase and optional parameters
- [ ] Bare passphrase is treated as equivalent to `hence://{passphrase}` with no parameters
- [ ] Bootstrap hints in the URI are used for initial peer connection (before mDNS/Kademlia)
- [ ] Bootstrap hints are cached in `plans.json` for subsequent uses
- [ ] `hence cp --p2p` prints the bare passphrase (always) and the full URI (when bootstrap hints are provided)
- [ ] Unknown passphrases trigger implicit join without a separate command
- [ ] Known passphrases resolve from cache without re-running SPAKE2
- [ ] The detection logic is shared across all commands — no command-specific handling
- [ ] Invalid passphrases (no peers found, wrong passphrase) produce clear error messages

**Trace:** TEST-007.9, TEST-007.10, CON-007.4

### REQ-007.9: Transparent Sync Lifecycle

The system SHALL sync with peers automatically when a P2P passphrase is used as a plan locator, with bounded timeouts that prioritize responsiveness over completeness.

**Sync strategy by command type:**

| Command Type | Examples | Pre-sync (inbound) | Post-sync (outbound) |
|-------------|----------|---------------------|----------------------|
| Read | `next`, `board`, `status`, `explain`, `assign` | ≤ 2s, then proceed with cached state | None |
| Write | `complete`, `claim`, `block`, `assert` | ≤ 2s | ≤ 5s, warn if no peers |
| Long-running | `watch`, `spawn` | Full sync (no timeout) | Continuous |
| Export | `cp {passphrase} file.spl` | ≤ 2s | None |
| Import | `cp file.spl {passphrase}` | ≤ 2s | ≤ 5s |

**Sync status in output:**

Every command that uses a P2P locator appends a sync status line:

```bash
$ hence next sunset-piano-falcon-copper
ready-auth, ready-models
(synced with 3 peers)

$ hence complete sunset-piano-falcon-copper auth
completed auth
(synced with 3 peers, 2 acknowledged)

$ hence next sunset-piano-falcon-copper    # offline
ready-models
(warning: offline, cached state from 14m ago)
```

**Acceptance Criteria:**

- [ ] Read commands complete within 2 seconds even if no peers are reachable
- [ ] Write commands mutate the local replica immediately (never fail due to network)
- [ ] Write commands attempt to propagate changes to at least one peer within 5 seconds
- [ ] Long-running commands maintain a persistent swarm connection for the duration
- [ ] Sync status is displayed after every command (peer count, or offline warning with age of cached state)
- [ ] If the local replica is empty (first use) and no peers are found within 30 seconds, the command fails with a clear error rather than proceeding with an empty plan

**Trace:** TEST-007.11, NFR-007.1

---

## Architecture Decisions

### ADR-007.1: Set-Union Sync over Append-Only Log vs. CRDT

**Context:** The current plan format is an append-only SPL text file (or append-only log on hence.run). We need to choose a state representation and sync protocol for decentralized coordination.

**Options considered:**

| Option | Pros | Cons |
|--------|------|------|
| A. Automerge CRDT | Automatic merge, offline-first, built-in history, Rust-native | ~2MB dependency for capabilities we don't need; SPL plans only append |
| **B. Set-union sync over plain .spl files** | Trivially correct for append-only data, ~200 lines, no new format, keeps .spl as the single plan format | Must build sync protocol (but it's simple); no edit/delete support (but we don't need it) |
| C. Git-based (shared repo) | Familiar, existing tooling | Merge conflicts on concurrent edits, heavyweight, requires git server |

**Decision:** Option B — Set-union sync over plain `.spl` files.

**Rationale:**

1. **Append-only data does not need CRDTs.** SPL plans are append-only by design. Agents add forms (`(given ...)`, `(claims ...)`, `(normally ...)`). They never edit or delete forms. The entire conflict resolution machinery of a CRDT is wasted on data that cannot conflict.

2. **Set-union is provably correct.** The union of two sets of forms is always well-defined. If agent A has forms {1, 2, 3} and agent B has forms {2, 3, 4}, sync produces {1, 2, 3, 4}. No ordering concerns — spindle derives the same conclusions regardless of form order.

3. **Single plan format.** The `.spl` text file remains the only plan format. No binary `.automerge` files, no import/export commands, no format bifurcation. A P2P replica is just a `.spl` file that happens to be encrypted at rest.

4. **Minimal implementation.** The sync protocol is: hash each form → exchange bloom filters → transfer missing forms. This is ~200 lines of Rust vs. pulling in the full Automerge crate (~2MB of dependency).

5. **Semantic conflicts are handled by spindle.** Two agents claiming the same task is not a sync conflict — it's a semantic situation that spindle's defeasible logic already resolves via superiority rules and chain cancellation. The sync layer's only job is to ensure all peers see all forms.

**Consequences:**

- No dependency on the `automerge` crate. Binary size increase comes only from `libp2p` + `spake2` + crypto crates.
- The version CAS mechanism from hence.run (REQ-004 §Concurrent Claim Safety) is replaced by set-union: both claims coexist, spindle resolves the winner.
- If hence ever needs edit or delete semantics for forms (currently not planned), the sync protocol would need to be revisited. For now, append-only is a firm invariant of the SPL data model.

### ADR-007.2: libp2p vs. Raw WebRTC vs. Custom Networking

**Context:** Agents need to discover each other and exchange sync messages over the network.

**Options considered:**

| Option | Pros | Cons |
|--------|------|------|
| A. Raw WebRTC (`webrtc-rs`) | P2P, browser-compatible | Must build signaling, discovery, NAT traversal, multiplexing |
| **B. libp2p (`rust-libp2p`)** | Production-grade, composable transports, built-in discovery, NAT traversal, pub/sub | Large dependency tree, async runtime required |
| C. Custom TCP/UDP protocol | Minimal dependencies | Must build everything from scratch |
| D. NATS / ZeroMQ | Message-oriented, battle-tested | Requires broker/server — defeats decentralization goal |

**Decision:** Option B — libp2p via `rust-libp2p`.

**Rationale:**

1. **Discovery solved.** mDNS for LAN (zero-config), Kademlia DHT for WAN (lightweight bootstrap nodes). No custom signaling server.

2. **NAT traversal solved.** DCUtR (Direct Connection Upgrade through Relay) + relay protocol. Peers behind NAT can connect through any relay-capable peer.

3. **Transport composability.** QUIC (preferred: encrypted, multiplexed, NAT-friendly) + TCP (fallback). WebRTC can be added later for browser-based agents without changing the protocol layer.

4. **Identity model.** libp2p PeerId is derived from a public key. hence already uses Ed25519 keypairs. They unify directly — one identity for both agent attribution and network addressing.

5. **Production-grade.** 5.4k stars, used by Polkadot, Lighthouse (Ethereum), IPFS. 22,900+ downstream projects.

**Consequences:**

- hence gains a dependency on `libp2p` and an async runtime (`tokio`). Binary size increases (~5-8MB).
- The CLI must manage a background async task for the libp2p swarm. Commands spawn the swarm, execute, sync, and shut down.
- Bootstrap nodes are needed for WAN discovery. These are stateless, trivial to run (~50 lines), and hold no plan data.

### ADR-007.3: SPAKE2 Passphrase Authentication vs. Alternatives

**Context:** P2P coordination requires a mechanism for agents to authenticate each other and establish a shared encryption key, without a central authority.

**Options considered:**

| Option | Pros | Cons |
|--------|------|------|
| A. Pre-shared key (manual exchange) | Simple, no protocol needed | UX burden: must securely transfer a 256-bit key |
| **B. SPAKE2 passphrase** | Human-friendly, one guess per attack, single round-trip | Requires SPAKE2 implementation; passphrase has limited entropy |
| C. Public key exchange + TOFU | No shared secret needed | Vulnerable to MitM on first connection |
| D. Certificate authority | Strong authentication | Requires CA infrastructure — defeats "zero infrastructure" goal |

**Decision:** Option B — SPAKE2 with human-readable passphrase.

**Rationale:**

1. **UX.** A 4-word passphrase (`sunset-piano-falcon-copper`) is trivially communicated over any channel — voice, chat, written note. No key files, no URLs, no accounts.

2. **Security.** SPAKE2 provides strong guarantees even with low-entropy passwords. An active attacker gets exactly one guess per protocol run. A passive eavesdropper learns nothing. 44 bits of passphrase entropy (22 bits online-only for the password half) is adequate because online guessing is the only attack vector.

3. **Precedent.** Martin Kleppmann (Automerge's creator) prototyped this exact pattern in `spake2-signal`: SPAKE2 passphrase → shared secret → encrypted P2P channel.

4. **Simplicity.** The `spake2` Rust crate is a single file, pure Rust, no C dependencies. One round-trip (33 bytes each direction on Ed25519 curve). No session management, no token refresh, no revocation list.

**Consequences:**

- Access control is binary: you have the passphrase or you don't. There is no read-only vs. append distinction (unlike hence.run capability tokens). ADR-007.4 addresses scoped access if needed.
- Passphrase compromise grants full access. Mitigation: passphrases can be rotated by creating a new plan and re-importing forms.

### ADR-007.4: Scoped Access via Derived Passphrases

**Context:** hence.run provides three access scopes (read, append, admin). The SPAKE2 model provides only binary access (have passphrase or don't). Some deployments may want read-only observers.

**Decision:** Defer. Ship with single-scope access (full access via passphrase). If scoped access is needed, implement it as:

```bash
$ hence new --p2p
Full access:      sunset-piano-falcon-copper
Read-only access: morning-cloud-gentle-spark

# Internally:
#   full_key = HKDF(spake2(full_passphrase), ...)
#   read_key = HKDF(full_key, info="read-only")
#
# Read-only peers can decrypt the document but their unsigned appends
# are rejected by other peers at the application layer.
```

**Rationale:** The primary use case (solo developer, small team) does not require scoped access. Adding it later is backwards-compatible — the HKDF derivation can produce additional keys without changing the SPAKE2 handshake.

### ADR-007.5: URI Scheme for Plan Identifiers

**Context:** The passphrase `sunset-piano-falcon-copper` is human-friendly but could collide with filenames, and cannot carry metadata like bootstrap node addresses for WAN discovery.

**Options considered:**

| Option | Pros | Cons |
|--------|------|------|
| A. Bare passphrase only | Simplest, easy to dictate | Ambiguous with filenames, no metadata |
| **B. `hence://` URI + bare passphrase shorthand** | Unambiguous, extensible, shareable, QR-codeable; bare form preserved for voice/whiteboard | Two forms to document |
| C. Custom format (`hence:sunset-piano-falcon-copper`) | Compact | Non-standard URI, some apps won't recognize it |
| D. HTTPS URL (e.g., `https://hence.run/join/sunset-piano-falcon-copper`) | Clickable in all apps | Re-introduces server dependency |

**Decision:** Option B — `hence://` URI with bare passphrase as shorthand.

**Rationale:**

1. **Two channels, two forms.** Passphrases are shared over two kinds of channels: human (voice, whiteboard, phone) and digital (chat, email, docs). The bare passphrase is optimized for human channels. The URI is optimized for digital channels where clickability, copy-paste, and embedded metadata matter.

2. **Bootstrap hints solve cold-start on WAN.** On LAN, mDNS finds peers automatically. On WAN, Kademlia needs bootstrap nodes. Embedding bootstrap addresses in the URI (`?bootstrap=node1:4001`) lets the creator share a self-contained join link — no separate "also configure this bootstrap node" instruction.

3. **Extensibility.** Query parameters can carry future metadata (plan name, expiry, scope) without changing the passphrase format or SPAKE2 protocol.

4. **OS integration.** A registered `hence://` URI handler enables "click to join" from browsers, chat apps, and documentation. This is a future nicety, not a launch requirement.

**Consequences:**

- The CLI must parse both `hence://sunset-piano-falcon-copper?...` and `sunset-piano-falcon-copper` as the same plan locator.
- `hence://` URI detection takes priority over file path detection in the plan locator resolution chain.
- Bootstrap hints from the URI are cached locally so subsequent uses of the bare passphrase also benefit.

### ADR-007.6: Split Passphrase for Discovery vs. Authentication

**Context:** The passphrase must enable both peer discovery (public — visible on the network) and authentication (private — SPAKE2). Deriving the discovery ID from the full passphrase would let a passive observer brute-force the authentication secret offline. Magic Wormhole avoids this by using a server-allocated nameplate, but we want to remain serverless.

**Options considered:**

| Option | Pros | Cons |
|--------|------|------|
| A. Argon2id(full passphrase) as discovery ID | Simplest; single derivation | Discovery hash derived from auth secret — brute-force reveals everything |
| B. Server-allocated nameplate (magic-wormhole model) | Proven; zero password leakage | Re-introduces a server dependency |
| **C. Split passphrase: nameplate half for discovery, full phrase for SPAKE2** | Serverless; brute-force only reveals plan membership, not keys | Nameplate half is brute-forceable (22 bits) — reveals plan identity |
| D. Two separate codes (discovery code + auth passphrase) | Clean separation | Two things to share — poor UX |

**Decision:** Option C — split the 4-word passphrase into nameplate (first 2 words) and password (last 2 words).

**Rationale:**

1. **Informed by magic-wormhole.** Magic Wormhole's [security analysis](https://magic-wormhole.readthedocs.io/en/latest/attacks.html) explicitly warns: "Using the secret words as part of the channel id isn't safe, since it would allow a network attacker, or the mailbox server, to deduce what the secret words are." Our split avoids this — the password words are never used for discovery.

2. **Threat model separation.** Brute-forcing the nameplate half (22 bits, ~4M candidates) reveals only plan membership — "someone on this network is participating in plan `sunset-piano`." This is a privacy concern, not a security breach. The encryption keys cannot be derived without the password half, which requires interactive SPAKE2.

3. **Online-only attacks on the password half.** Even knowing the nameplate, an attacker must guess the remaining 22 bits via live SPAKE2 handshakes with a real peer. Each attempt is detectable and rate-limitable. At 10 attempts/min (rate-limited), brute-force takes ~290 days. At 1 attempt/sec (no rate limiting), ~49 days. Peers can block suspicious sources.

4. **Single passphrase UX.** The user shares one thing: `sunset-piano-falcon-copper`. The split is internal and invisible. No separate discovery code.

5. **Still serverless.** Unlike magic-wormhole, we don't need a server to allocate nameplates. Both sides independently derive the discovery ID from the first 2 words.

**Argon2id parameters (for nameplate half → discovery_id):**

```
Argon2id:
  input: first 2 words of passphrase (e.g., "sunset-piano")
  time_cost: 3          (3 iterations)
  memory_cost: 65536    (64 MB)
  parallelism: 1        (single-threaded derivation)
  output_len: 32        (256-bit discovery_id)
  salt: "hence-discover-v1" (fixed, domain-separated)
```

Argon2id is used even though the nameplate half is brute-forceable (22 bits) to raise the cost from instant to ~9 hours (at 128ms/candidate on GPU). This doesn't prevent a determined attacker from enumerating the namespace, but it prevents casual enumeration and raises the bar for mass surveillance of the DHT.

**Consequences:**

- The passphrase is a single 4-word string, but its security properties depend on which half an attacker compromises.
- Nameplate collision: Two plans with the same first 2 words share a discovery_id. Peers distinguish them during SPAKE2 — wrong password → confirmation failure → disconnect. This is benign: the joiner simply tries the next peer advertising the same discovery_id.
- Users who need higher security can use `--words 6` (3+3 split, 33 bits per half).
- Adds `argon2` crate dependency (~200KB).

### ADR-007.7: Sync Lifecycle — Per-Command vs. Daemon

**Context:** When the user runs `hence next sunset-piano-falcon-copper`, the CLI needs to sync with peers. This requires starting the libp2p swarm, which has non-trivial startup cost. Should we start/stop per command, or run a persistent daemon?

**Options considered:**

| Option | Pros | Cons |
|--------|------|------|
| **A. Per-command with bounded timeout** | Simple, no daemon management, no orphan processes | 1-2s overhead per command for swarm startup |
| B. Persistent daemon (like ssh-agent) | Instant commands after first start | Must manage daemon lifecycle, crash recovery, socket communication |
| C. Socket-activated daemon with idle timeout | Best latency after first command, auto-cleanup | Complex, must handle stale sockets, platform differences |

**Decision:** Option A — per-command with bounded timeout. Revisit if latency becomes a user complaint.

**Rationale:**

1. **Simplicity.** hence is a CLI tool. Users expect `hence next` to be a self-contained invocation that starts, runs, and exits. A background daemon adds operational complexity (orphan processes, stale sockets, crash recovery).

2. **Bounded overhead.** The sync timeout (2s for reads, 5s for writes) is acceptable for a CLI workflow. Most operations after the first command hit a warm local replica and complete in under 500ms (sync happens concurrently with reasoning).

3. **Long-running commands don't pay the tax.** `hence watch` and `hence spawn` keep the swarm running for their full duration. These are the commands where sync latency matters most, and they already avoid per-command overhead.

4. **Upgradeable.** A daemon can be added later as an optional optimization (`hence daemon start`) without changing the CLI interface. The per-command path remains the default.

**Consequences:**

- Each CLI invocation that uses a P2P passphrase incurs swarm startup cost (typically 200-500ms).
- Rapid successive commands (`hence next` → `hence claim` → `hence next`) each start and stop the swarm independently. This is acceptable because the local replica is the source of truth — the second `hence next` reads the locally-mutated replica immediately, then syncs in bounded time.

---

## Contracts

### CON-007.1: Set-Union Sync Protocol

**Protocol: `/hence/sync/1.0.0`**

```rust
/// Identity of a form in the plan — content-addressed.
pub type FormId = [u8; 32]; // SHA-256(canonical_form_bytes)

/// Compute the identity of an SPL form.
pub fn form_id(form: &str) -> FormId {
    let mut hasher = Sha256::new();
    hasher.update(form.as_bytes());
    hasher.finalize().into()
}

/// Sync request: "here's what I have, what am I missing?"
pub struct SyncRequest {
    /// Bloom filter of all form_ids the sender has.
    pub have: BloomFilter,
    /// Number of forms the sender has (for estimating divergence).
    pub count: u32,
}

/// Sync response: "here are the forms you're missing, and here's what I have."
pub struct SyncResponse {
    /// Forms the requester is missing (full SPL text).
    pub forms: Vec<String>,
    /// Bloom filter of all form_ids the responder has.
    pub have: BloomFilter,
    /// Number of forms the responder has.
    pub count: u32,
}

/// Follow-up: "here are the forms you're missing."
pub struct SyncFollowUp {
    /// Forms the responder is missing (full SPL text).
    pub forms: Vec<String>,
}

/// Bloom filter parameters:
///   - 10 bits per element
///   - 7 hash functions (k=7)
///   - FPR ≈ 0.8% at capacity
///   - Size: ceil(10 * n / 8) bytes (e.g., 12.5KB for 10,000 forms)
```

**Protocol sequence:**

```
Initiator (I)                              Responder (R)
─────────────────────────────────────────────────────────

1. I → R:  SyncRequest { have: bloom(I.form_ids), count: |I.forms| }

2. R computes: missing_for_I = { f ∈ R.forms | form_id(f) ∉ I.bloom }
   R → I:  SyncResponse {
              forms: missing_for_I,
              have: bloom(R.form_ids),
              count: |R.forms|
           }

3. I appends received forms to replica.
   I computes: missing_for_R = { f ∈ I.forms | form_id(f) ∉ R.bloom }
   I → R:  SyncFollowUp { forms: missing_for_R }

4. R appends received forms to replica.
   Both peers are converged.
```

**All messages are encrypted with the plan's `enc_key` (XChaCha20-Poly1305).**

**Pre-conditions:**
- Both peers have completed SPAKE2 authentication and derived shared keys
- Forms are valid SPL syntax

**Post-conditions:**
- After sync, both peers have the union of their form sets
- No forms are lost or duplicated (form_id-based deduplication)

**Error model:**
- Malformed messages → drop connection
- Bloom filter false positives → forms are not transferred in this round; resolved in next sync
- Oversized messages (>1MB) → reject, request chunked transfer

**Implements:** REQ-007.1

**Verified by:** TEST-007.1

### CON-007.2: libp2p Network Behaviour

```rust
/// Combined NetworkBehaviour for hence P2P coordination.
#[derive(NetworkBehaviour)]
pub struct HenceBehaviour {
    /// Point-to-point set-union sync protocol.
    pub sync: request_response::Behaviour<FormSyncCodec>,

    /// Pub/sub for broadcasting change notifications.
    pub gossip: gossipsub::Behaviour,

    /// LAN peer discovery.
    pub mdns: mdns::tokio::Behaviour,

    /// WAN peer discovery.
    pub kademlia: kad::Behaviour<kad::store::MemoryStore>,

    /// Peer metadata exchange.
    pub identify: identify::Behaviour,
}

/// Codec for set-union sync messages over libp2p request-response.
pub struct FormSyncCodec;

/// Protocol identifier.
const SYNC_PROTOCOL: &str = "/hence/sync/1.0.0";

/// Gossipsub topic for a plan (keyed by discovery_id).
fn plan_topic(discovery_id: &DiscoveryId) -> gossipsub::IdentTopic {
    gossipsub::IdentTopic::new(format!("hence/plan/{}", hex::encode(&discovery_id.0[..16])))
}
```

**Message types:**

| Direction | Protocol | Payload |
|-----------|----------|---------|
| Request | `/hence/sync/1.0.0` | `SyncRequest` or `SyncFollowUp` (encrypted) |
| Response | `/hence/sync/1.0.0` | `SyncResponse` (encrypted) |
| Broadcast | gossipsub `hence/plan/{discovery_id}` | `{ "peer": PeerId, "form_count": N }` (HMAC-authenticated) |

**Implements:** REQ-007.2

**Verified by:** TEST-007.2

### CON-007.3: Discovery and Authentication Protocol

```rust
/// Discovery identifier derived from the nameplate half of the passphrase.
/// Published on mDNS and Kademlia for peer discovery.
/// Brute-forceable (22 bits) — reveals plan membership, not encryption keys.
pub struct DiscoveryId(pub [u8; 32]);

/// Split a passphrase into nameplate and password halves.
pub fn split_passphrase(passphrase: &str) -> (&str, &str) {
    // "sunset-piano-falcon-copper" → ("sunset-piano", "falcon-copper")
    let words: Vec<&str> = passphrase.split('-').collect();
    let mid = words.len() / 2;
    // Join first `mid` words as nameplate, last `mid` words as password
    (nameplate_half, password_half)
}

/// Derive discovery ID from the NAMEPLATE HALF ONLY using Argon2id.
/// The password half is never an input to this function.
pub fn derive_discovery_id(nameplate_half: &str) -> DiscoveryId {
    let params = argon2::Params::new(65536, 3, 1, Some(32)).unwrap();
    let argon2 = argon2::Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        params,
    );
    let mut out = [0u8; 32];
    argon2.hash_password_into(
        nameplate_half.as_bytes(),
        b"hence-discover-v1",
        &mut out,
    ).unwrap();
    DiscoveryId(out)
}

/// Credentials derived after SPAKE2 handshake.
pub struct PlanCredentials {
    pub discovery_id: DiscoveryId,
    pub enc_key: [u8; 32],   // XChaCha20-Poly1305 sync + storage encryption
    pub mac_key: [u8; 32],   // HMAC-SHA256 for gossipsub authentication
    pub auth_token: [u8; 32], // Post-SPAKE2 confirmation
}

/// Derive plan credentials from SPAKE2 shared secret.
/// SPAKE2 uses the FULL passphrase (all 4 words) as input.
pub fn derive_plan_keys(
    shared_secret: &[u8],
    discovery_id: &DiscoveryId,
) -> PlanCredentials {
    let enc_key = hkdf(shared_secret, b"hence-plan-v1-enc", &discovery_id.0);
    let mac_key = hkdf(shared_secret, b"hence-plan-v1-mac", &discovery_id.0);
    let auth_token = hkdf(shared_secret, b"hence-plan-v1-auth", &discovery_id.0);
    PlanCredentials { discovery_id: discovery_id.clone(), enc_key, mac_key, auth_token }
}
```

**Full protocol sequence (discovery → authentication → sync):**

```
Passphrase: "sunset-piano-falcon-copper"
             ╰─nameplate──╯ ╰─password─╯

Joiner (B)                                     Existing peer (A)
───────────────────────────────────────────────────────────────────

Phase 1: Discovery (nameplate half only — no secrets)

1. disc_id = Argon2id("sunset-piano")
   (password half "falcon-copper" is NOT
    an input to discovery)
                                                 (A is advertising disc_id
                                                  on mDNS and/or Kademlia)
2. Search mDNS for disc_id
   Search Kademlia for disc_id
   Connect to bootstrap hints (if URI provided)
                                                 3. A accepts connection
                                                    (rate limit: ≤ 10 SPAKE2
                                                     attempts/min per PeerId)

Phase 2: SPAKE2 Authentication (full passphrase)

4. spake_b = SPAKE2_B::new("sunset-piano-falcon-copper")
   msg_b = spake_b.generate_msg()
                    ── msg_b (33B) ──►
                                                 5. spake_a = SPAKE2_A::new("sunset-piano-falcon-copper")
                                                    msg_a = spake_a.generate_msg()
                    ◄── msg_a (33B) ──
6. secret_b = spake_b.finish(msg_a)
                                                 7. secret_a = spake_a.finish(msg_b)

   Both derive: keys = derive_plan_keys(secret, disc_id)

Phase 3: Confirmation

8. confirm_b = HMAC(keys.auth_token, msg_b ‖ msg_a)
                    ── confirm_b ──►
                                                 9. verify confirm_b ✓
                                                    confirm_a = HMAC(keys.auth_token, msg_a ‖ msg_b)
                    ◄── confirm_a ──
10. verify confirm_a ✓

Phase 4: Set-Union Sync (encrypted with keys.enc_key)

11. B: "I have 0 forms"  (SyncRequest with empty bloom)
    A: "Here are all 47 forms"  (SyncResponse)
    B writes forms to local .spl replica

12. B subscribes to gossipsub topic: hence/plan/{hex(disc_id[..16])}
    B is now a full peer.
```

**Security properties of the split:**

| What an attacker learns | How | Risk |
|-------------------------|-----|------|
| Discovery ID (on network) | Observe mDNS/Kademlia | Can brute-force nameplate half (22 bits) to learn plan identity. Cannot derive encryption keys. |
| Nameplate half ("sunset-piano") | Brute-force discovery_id | Knows you participate in this plan. Still needs password half for SPAKE2. |
| Nothing about password half | Never on network | Must guess online via SPAKE2 (rate-limited, detectable). |

**Nameplate collision handling:**

Two plans with the same first 2 words (e.g., `sunset-piano-falcon-copper` and `sunset-piano-amber-clock`) share a discovery_id. When a joiner connects to a peer advertising this discovery_id:
- SPAKE2 runs with the joiner's full passphrase
- If the password halves differ → confirmation fails → disconnect
- Joiner tries the next peer advertising the same discovery_id
- Eventually finds a peer with the matching full passphrase

This is benign and self-resolving. With 2048^2 = ~4M possible nameplate values, collisions are rare.

**Error model:**
- Confirmation HMAC mismatch → wrong passphrase → close connection, try next peer
- Rate limit exceeded → 429-equivalent, try again after cooldown
- Timeout (10 seconds) → peer unreachable → try next discovered peer
- No peers found within 30 seconds → error: "No peers found for this passphrase"

**Implements:** REQ-007.3

**Verified by:** TEST-007.3, TEST-007.4

### CON-007.4: Plan Locator URI Format

```
hence-uri     = "hence://" passphrase [ "?" params ]
passphrase    = word "-" word "-" word "-" word
word          = 1*( ALPHA )                    ; lowercase, from BIP-39 2048-word list
params        = param *( "&" param )
param         = bootstrap-param / name-param
bootstrap-param = "bootstrap=" host ":" port   ; repeatable
name-param    = "name=" 1*pchar                ; URL-encoded plan name
host          = IPv4 / IPv6 / hostname
port          = 1*5DIGIT
```

**Examples:**

```
hence://sunset-piano-falcon-copper
hence://sunset-piano-falcon-copper?bootstrap=node1.example.com:4001
hence://sunset-piano-falcon-copper?bootstrap=10.0.0.5:4001&bootstrap=10.0.1.3:4001
hence://sunset-piano-falcon-copper?bootstrap=node1.example.com:4001&name=auth-refactor
```

**Parsing contract:**

```rust
pub struct PlanLocator {
    pub passphrase: String,          // "sunset-piano-falcon-copper"
    pub bootstrap: Vec<SocketAddr>,  // Optional peer address hints
    pub name: Option<String>,        // Optional human-readable name
}

impl PlanLocator {
    /// Parse from URI string or bare passphrase.
    /// Returns None if the input is not a valid plan locator.
    pub fn parse(input: &str) -> Option<Self>;

    /// Format as full URI (with parameters if present).
    pub fn to_uri(&self) -> String;

    /// Format as bare passphrase (parameters omitted).
    pub fn to_passphrase(&self) -> &str;
}
```

**Pre-conditions:**
- All 4 words exist in the BIP-39 English wordlist (2048 words)
- Bootstrap addresses are valid socket addresses
- Name is URL-encoded UTF-8

**Post-conditions:**
- `PlanLocator::parse("sunset-piano-falcon-copper")` and `PlanLocator::parse("hence://sunset-piano-falcon-copper")` produce the same `passphrase` field
- `to_uri()` produces a valid URI that round-trips through `parse()`

**Implements:** REQ-007.8

**Verified by:** TEST-007.9

---

## Non-Functional Requirements

### NFR-007.1: Sync Latency

Set-union sync latency SHALL be ≤ 100ms at 95th percentile for LAN peers (same subnet), and ≤ 2 seconds at 95th percentile for WAN peers (via Kademlia + relay).

**Trace:** TEST-007.2

### NFR-007.2: Plan Size

A plan with 10,000 forms (large multi-agent project) SHALL produce a bloom filter ≤ 15KB for sync negotiation. Sync of a single new form against a 10,000-form plan SHALL transfer ≤ 5KB (bloom filter + one form).

**Trace:** TEST-007.1

### NFR-007.3: Peer Scalability

The libp2p swarm SHALL support ≤ 64 simultaneously connected peers per plan without degradation. Gossipsub mesh parameters SHALL be tuned accordingly (mesh_n=6, mesh_n_low=4, mesh_n_high=12).

**Trace:** TEST-007.2

### NFR-007.4: Binary Size Impact

The addition of `libp2p`, `spake2`, and crypto dependencies SHALL increase the hence release binary size by ≤ 12MB.

**Trace:** TEST-007.12

### NFR-007.5: Startup Time

`hence next {passphrase}` (cached replica, no sync needed) SHALL complete in ≤ 500ms for a plan with 1,000 forms. The libp2p swarm startup overhead (when networking is needed) SHALL be ≤ 2 seconds.

**Trace:** TEST-007.12

---

## Test Specifications

### TEST-007.1: Set-Union Sync Correctness

**Given:** Two peers A and B. A has forms {f1, f2, f3}. B has forms {f2, f3, f4}.
**When:** A and B run the set-union sync protocol.
**Then:** Both A and B end up with forms {f1, f2, f3, f4}. No forms are duplicated. Spindle derives identical conclusions on both.

### TEST-007.2: LAN Peer Discovery and Sync

**Given:** Two hence processes on the same machine (different ports), sharing the same plan passphrase.
**When:** Process A appends a form `(given completed-auth)`.
**Then:** Process B's local replica contains the new form within 5 seconds.

### TEST-007.3: SPAKE2 Authentication — Correct Passphrase

**Given:** Two agents with the same passphrase `sunset-piano-falcon-copper`.
**When:** They connect and run the SPAKE2 handshake.
**Then:** Both derive identical `enc_key`, `mac_key`, and `auth_token` values. Confirmation round succeeds.

### TEST-007.4: SPAKE2 Authentication — Wrong Passphrase

**Given:** Agent A with passphrase `sunset-piano-falcon-copper`, Agent B with `forest-river-amber-clock`.
**When:** They connect and run the SPAKE2 handshake.
**Then:** Confirmation round fails. Connection is closed. No plan data is exchanged.

### TEST-007.5: Offline Edit and Reconnection

**Given:** Two agents A and B, initially synced on a plan with `task-auth` and `task-models`.
**When:**
  1. Network is disconnected.
  2. Agent A runs `hence complete {passphrase} auth`.
  3. Agent B runs `hence complete {passphrase} models`.
  4. Network is reconnected.
**Then:** Both agents converge to a replica containing both `completed-auth` and `completed-models`. Spindle on both agents derives identical conclusions.

### TEST-007.6: Concurrent Claim Merge

**Given:** Two agents A and B, both see `ready-auth`.
**When:** Both concurrently run `hence claim {passphrase} auth` while offline.
**Then:** After sync, the replica contains both claim forms. Spindle's superiority rules determine the winner. Both agents agree on which agent holds the claim.

### TEST-007.7: Encrypted Replica At Rest

**Given:** A plan replica saved to disk with passphrase `sunset-piano-falcon-copper`.
**When:** The file is read without the passphrase (raw bytes).
**Then:** No SPL forms, plan ID, or metadata are recoverable from the file contents.

### TEST-007.8: Equivalence with Local SPL File

**Given:** A plan available as `plan.spl` (local file) and as P2P plan `sunset-piano-falcon-copper` (same forms).
**When:** The following commands are run against both:
  - `hence next`
  - `hence status`
  - `hence board`
  - `hence explain ready-auth`
  - `hence assign`
**Then:** All commands produce identical output (modulo sync status line and plan source path).

### TEST-007.9: Plan Locator URI Parsing

**Given:** The following inputs:

| Input | Expected |
|-------|----------|
| `sunset-piano-falcon-copper` | passphrase=`sunset-piano-falcon-copper`, bootstrap=[], name=None |
| `hence://sunset-piano-falcon-copper` | passphrase=`sunset-piano-falcon-copper`, bootstrap=[], name=None |
| `hence://sunset-piano-falcon-copper?bootstrap=10.0.0.5:4001` | passphrase=`sunset-piano-falcon-copper`, bootstrap=[10.0.0.5:4001], name=None |
| `hence://sunset-piano-falcon-copper?bootstrap=a:4001&bootstrap=b:4001&name=auth` | passphrase=`sunset-piano-falcon-copper`, bootstrap=[a:4001, b:4001], name=Some("auth") |
| `plan.spl` | Not a plan locator (returns None) |
| `https://hence.run/p/abc` | Not a plan locator (returns None) |
| `hello-world` | Not a plan locator (returns None, only 2 words) |
| `not-real-words-zzzq` | Not a plan locator (returns None, words not in BIP-39 list) |
| `hello` | Not a plan locator (returns None, only 1 word) |

**When:** Each input is passed to `PlanLocator::parse()`.
**Then:** The parsed output matches the expected values.

### TEST-007.10: Implicit Join on First Use

**Given:** Two agents A and B. Agent A has created a P2P plan with passphrase `sunset-piano-falcon-copper` containing `task-auth` and `task-models`. Agent B has never used this passphrase.
**When:** Agent B runs `hence next sunset-piano-falcon-copper` for the first time.
**Then:**
  1. Agent B discovers Agent A via mDNS or bootstrap hints
  2. SPAKE2 handshake succeeds
  3. Full form set is synced to Agent B
  4. Agent B sees `ready-auth, ready-models` in output
  5. `~/.config/hence/plans.json` now contains an entry for `sunset-piano-falcon-copper`
  6. Subsequent `hence next sunset-piano-falcon-copper` resolves from cache

### TEST-007.11: `hence cp` Local-to-P2P Round-Trip

**Given:** A local plan file `plan.spl` with 47 forms.
**When:**
  1. `hence cp plan.spl --p2p` → outputs passphrase `sunset-piano-falcon-copper`
  2. `hence cp sunset-piano-falcon-copper exported.spl` → exports to local file
**Then:** Spindle produces identical conclusions from `plan.spl` and `exported.spl`.

### TEST-007.12: Offline Write with Sync on Reconnection

**Given:** Agent A is offline, holding a cached replica of `sunset-piano-falcon-copper`.
**When:** Agent A runs `hence complete sunset-piano-falcon-copper auth`.
**Then:**
  1. Command succeeds immediately (local replica mutated)
  2. Output includes `(warning: offline, saved locally)`
  3. When Agent A regains network and runs any command with `sunset-piano-falcon-copper`, the change syncs to peers

---

## Implementation Plan

### Phase 1: Set-Union Sync Core and Plan Locator (No Networking)

- [ ] Implement `form_id` (SHA-256 content hash) and bloom filter
- [ ] Implement set-union sync logic (CON-007.1) — in-memory, no networking
- [ ] Implement `PlanLocator` parser (CON-007.4) — `hence://` URI + bare passphrase
- [ ] Implement plan locator detection in CLI argument dispatch (REQ-007.8)
- [ ] Implement local replica storage (`~/.local/share/hence/replicas/`) as plain `.spl` files
- [ ] Implement `plans.json` registry for cached plan metadata
- [ ] Implement `hence cp plan.spl --p2p` (creates new P2P plan, prints passphrase)
- [ ] Implement `hence cp {passphrase} plan.spl` (exports to local file)
- [ ] Implement `hence cp plan.spl {passphrase}` (appends to existing plan)
- [ ] Wire all existing commands to resolve passphrase locators to local replicas
- [ ] Implement `hence ls` P2P plan listing
- [ ] Implement `hence forget {passphrase}`
- [ ] Implement encrypted replica storage (REQ-007.7)
- [ ] TEST-007.1, TEST-007.7, TEST-007.8, TEST-007.9, TEST-007.11

**Milestone:** `hence cp plan.spl --p2p` → passphrase → `hence next {passphrase}` works locally. Set-union sync tested in-memory.

### Phase 2: libp2p Swarm and LAN Sync

- [ ] Add `libp2p` and `tokio` dependencies
- [ ] Implement `HenceBehaviour` (CON-007.2)
- [ ] Implement `FormSyncCodec` (`/hence/sync/1.0.0`) — set-union sync over request-response
- [ ] Implement gossipsub change notifications
- [ ] Implement mDNS discovery
- [ ] Implement per-command sync lifecycle with bounded timeouts (REQ-007.9)
- [ ] Unify Ed25519 identity with libp2p PeerId (REQ-007.4)
- [ ] TEST-007.2, TEST-007.12

**Milestone:** Two agents on the same LAN sync a plan via mDNS. `hence complete sunset-piano-falcon-copper auth` on Agent A is visible to Agent B within 5 seconds.

### Phase 3: SPAKE2 Authentication

- [ ] Add `spake2` and `argon2` crate dependencies
- [ ] Implement passphrase generation (BIP-39 wordlist)
- [ ] Implement split passphrase: nameplate → Argon2id → discovery_id
- [ ] Implement SPAKE2 handshake protocol (CON-007.3)
- [ ] Implement HKDF key derivation for enc/mac/auth keys
- [ ] Implement implicit join on first passphrase use (REQ-007.8)
- [ ] Encrypt all sync traffic with derived `enc_key`
- [ ] Authenticate gossipsub messages with derived `mac_key`
- [ ] Implement SPAKE2 rate limiting
- [ ] TEST-007.3, TEST-007.4, TEST-007.10

**Milestone:** `hence next sunset-piano-falcon-copper` on a fresh machine discovers peers, authenticates via SPAKE2, syncs, and shows results in one invocation.

### Phase 4: WAN Discovery and Hardening

- [ ] Implement Kademlia DHT integration with bootstrap nodes
- [ ] Implement bootstrap hint parsing from `hence://` URI
- [ ] Implement relay protocol for NAT traversal (DCUtR)
- [ ] Publish a minimal bootstrap node binary
- [ ] Implement offline operation and reconnection (REQ-007.5)
- [ ] Performance tuning: gossipsub mesh parameters, sync batching
- [ ] TEST-007.5, TEST-007.6
- [ ] NFR benchmarks

**Milestone:** Agents on different networks coordinate via `hence://sunset-piano-falcon-copper?bootstrap=node1:4001` with no server beyond lightweight bootstrap nodes.

---

## Dependency Summary

```toml
[dependencies]
# P2P networking
libp2p = { version = "0.54", features = [
    "tokio", "noise", "yamux",
    "tcp", "quic", "dns",
    "mdns", "kad",
    "gossipsub", "request-response",
    "identify", "relay", "dcutr",
] }
tokio = { version = "1", features = ["rt-multi-thread", "sync", "time", "macros"] }

# Authentication
spake2 = "0.4"

# Encryption and key derivation
chacha20poly1305 = "0.10"   # XChaCha20-Poly1305 AEAD
hkdf = "0.12"               # HKDF-SHA256 key derivation
argon2 = "0.5"              # Argon2id for discovery_id derivation
sha2 = "0.10"               # SHA-256 for form identity

# Existing (unchanged)
ed25519-dalek = "2"
```

---

## Traceability

```
REQ-007.1  (set-union sync)           → TEST-007.1               → CON-007.1           → ADR-007.1
REQ-007.2  (libp2p networking)        → TEST-007.2               → CON-007.2           → ADR-007.2
REQ-007.3  (SPAKE2 auth + discovery)  → TEST-007.3, TEST-007.4   → CON-007.3           → ADR-007.3, ADR-007.6
REQ-007.4  (identity unification)     → TEST-007.4
REQ-007.5  (offline operation)        → TEST-007.5, TEST-007.6, TEST-007.12
REQ-007.6  (CLI integration)          → TEST-007.8, TEST-007.11  → CON-007.4
REQ-007.7  (encrypted storage)        → TEST-007.7
REQ-007.8  (plan locator + URI)       → TEST-007.9, TEST-007.10  → CON-007.4           → ADR-007.5
REQ-007.9  (sync lifecycle)           → TEST-007.12              →                      → ADR-007.7

NFR-007.1 (sync latency)              → TEST-007.2
NFR-007.2 (plan size)                 → TEST-007.1
NFR-007.3 (peer scalability)          → TEST-007.2
NFR-007.4 (binary size)               → TEST-007.12
NFR-007.5 (startup time)              → TEST-007.12

ADR-007.1 (set-union vs CRDT)
ADR-007.2 (libp2p vs raw WebRTC)
ADR-007.3 (SPAKE2 vs alternatives)
ADR-007.4 (scoped access — deferred)
ADR-007.5 (URI scheme for plan IDs)
ADR-007.6 (split passphrase — discovery vs auth)
ADR-007.7 (sync lifecycle — per-command vs daemon)
```
