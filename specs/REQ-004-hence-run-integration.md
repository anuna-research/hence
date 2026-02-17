# REQ-004: Hence.run Integration

## Overview

Enable `hence` CLI to work with hosted plans on hence.run, using capability URLs instead of local file paths. All existing subcommands work unchanged — the CLI detects URL vs file path and routes accordingly.

**Repository:** `hence` (CLI), `hence-run` (backend)
**Depends on:** hence.run worker API (POST /create, /p/{token}/*)

---

## Implementation Status

| Component | Status | Location |
|-----------|--------|----------|
| URL detection in CLI | DONE | `main.rkt:165-185` |
| `hence new` command | DONE | `main.rkt:793-830` |
| `hence cp` command | DONE | `main.rkt:879-930` |
| `hence ls` command | DONE | `main.rkt:932-960` |
| `hence rm` command | DONE | `main.rkt:962-995` |
| Ed25519 signing for remote append | DONE | `main.rkt:243-300` |
| Local credential storage | DONE | `~/.config/hence/` |
| Route read commands (next/board/explain) | DONE | `main.rkt:159-163` |
| Route write commands (complete/claim/block/assert) | DONE | `main.rkt:1173-1255, 1289-1386, 1257-1287, 1458-1555` |

---

## Core Concept

```bash
# Local file (existing behavior)
hence next plan.spl

# Remote plan (new behavior)
hence next https://hence.run/p/{token}
```

The CLI detects if the first argument is a URL or file path:
- **File path:** Read/write local `.spl` file (current behavior)
- **URL:** Use hence.run API with capability token

---

## Plan Management Commands

### `hence new [file.spl]`

Create a new hosted plan on hence.run.

```bash
# Create empty hosted plan
hence new
# → https://hence.run/p/abc123

# Create from local file
hence new plan.spl
# → Uploaded 47 claims
# → https://hence.run/p/abc123
```

**Behavior:**
1. POST to hence.run/create → receive capability tokens
2. If file provided, POST each claim to /p/{token}/append
3. Store admin capability locally (~/.config/hence/plans.json)
4. Output append URL (shareable with agents)

### `hence cp <src> [dst]`

Copy plans between local and remote.

```bash
# Remote → Local
hence cp https://hence.run/p/abc123 plan.spl
# → Copied 47 claims to plan.spl

hence cp https://hence.run/p/abc123
# → Copied 47 claims to abc123.spl

# Local → Remote (append new claims)
hence cp plan.spl https://hence.run/p/abc123
# → Appended 12 new claims
```

**Behavior:**
- Detects direction from URL position
- Remote → Local: GET /log, write SPL file
- Local → Remote: Compare, POST new claims to /append

### `hence ls`

List hosted plans with stored admin capabilities.

```bash
hence ls
# PLAN        CLAIMS  URL
# abc123      47      https://hence.run/p/...
# def456      123     https://hence.run/p/...
```

### `hence rm <url>`

Archive a hosted plan (requires admin capability).

```bash
hence rm https://hence.run/p/abc123
# → Archived abc123
```

---

## URL Routing for Existing Commands

All existing commands work with URLs:

| Command | Local File | Remote URL |
|---------|------------|------------|
| `hence next` | Read file, reason | GET /log, reason locally |
| `hence complete` | Append to file | POST /append (signed) |
| `hence claim` | Append to file | POST /append (signed) |
| `hence block` | Append to file | POST /append (signed) |
| `hence assert` | Append to file | POST /append (signed) |
| `hence explain` | Read file, reason | GET /log, reason locally |
| `hence board` | Read file, reason | GET /log, reason locally |

**Read operations:** Fetch log, reason locally with spindle
**Write operations:** Sign claim with Ed25519, POST to /append

---

## Ed25519 Identity

The CLI maintains a local Ed25519 keypair for signing claims.

```
~/.config/hence/
├── identity.json      # { publicKey, privateKey }
└── plans.json         # { planId: { admin, append, read, created } }
```

### First Run

```bash
hence new plan.spl
# → Generated new identity: pk_abc123...
# → Created: https://hence.run/p/...
```

### Signing Flow

```
1. User runs: hence complete https://hence.run/p/abc123 design
2. CLI creates claim: (given completed-design)
3. CLI signs claim with local Ed25519 key
4. CLI POSTs to /p/abc123/append:
   {
     "payload": "(given completed-design)",
     "sig": "base64...",
     "pubkey": "base64..."
   }
5. Worker verifies signature
6. Durable Object appends to log
7. WebSocket broadcasts to connected agents
```

---

## API Contract

**Base URL:** `https://hence.run`
**OpenAPI Spec:** `hence-run/worker/openapi.yaml`

### Endpoints

| Endpoint | Method | Scope | Purpose |
|----------|--------|-------|---------|
| `/create` | POST | — | Create new plan, get capabilities |
| `/p/new` | POST | — | Alias for /create |
| `/p/{token}/log` | GET | read | Fetch all log entries |
| `/p/{token}/append` | POST | append | Append signed claims |
| `/p/{token}/metrics` | GET | admin | Plan usage stats |
| `/p/{token}/archive` | POST | admin | Archive and delete plan |
| `/p/{token}` | WS | read | Real-time sync via WebSocket |

### Capability Token Format

Tokens are base64url-encoded, 76 characters (57 bytes):
```
plan_id (16 bytes) + scope (1 byte) + expiry (8 bytes) + hmac (32 bytes)
```

Scope values: `0x00` = read, `0x01` = append, `0x02` = admin

### POST /create Response

```json
{
  "plan_id": "uuid",
  "capabilities": {
    "admin": "base64url...",   // no expiry
    "append": "base64url...",  // 7 day expiry
    "read": "base64url..."     // 30 day expiry
  },
  "urls": {
    "admin": "https://hence.run/p/{admin_token}",
    "append": "https://hence.run/p/{append_token}",
    "read": "https://hence.run/p/{read_token}"
  }
}
```

### POST /p/{token}/append Request

```json
{
  "payload": {
    "type": "append",
    "forms": ["(given completed-design)", "(given task-impl)"],
    "expected_version": 3
  },
  "sig": "base64url Ed25519 signature of JSON.stringify(payload)",
  "pubkey": "base64url Ed25519 public key (32 bytes)"
}
```

The `expected_version` field is **required** when `forms` contain versioned literals (`claim-v*` or `unclaim-v*`) and **omitted** for unversioned mutations (result entries like `completed-*`, `failed-*`, `needs-review-*`). See "Concurrent Claim Safety Contract" below.

### POST /p/{token}/append Response

**Success:**
```json
{
  "seq": 42,
  "ts": "2026-01-26T03:46:28Z",
  "agent": "ed25519:abc12345"
}
```

**Version conflict** (when `expected_version` doesn't match):
```json
{
  "error": "version_conflict",
  "current_max": 2
}
```
HTTP 409. The client should recompute N = `current_max` + 1, re-construct the SPL forms with the new N, re-sign, and retry.

**Missing expected_version** (versioned forms submitted without CAS):
```json
{
  "error": "missing_expected_version"
}
```
HTTP 400. The client must include `expected_version` for claim/unclaim entries.

### GET /p/{token}/log Response

```json
{
  "entries": [
    {
      "seq": 1,
      "ts": "2026-01-26T03:40:00Z",
      "agent": "ed25519:abc12345",
      "forms": ["(given task-design)"],
      "sig": "base64url..."
    }
  ],
  "total": 1
}
```

### WebSocket Messages

| Message Type | Direction | Purpose |
|--------------|-----------|---------|
| `sync` | client→server | Request missed entries, submit pending |
| `sync_ack` | server→client | Confirm pending, send missed entries |
| `entry` | server→client | Broadcast new entry to all clients |
| `ping`/`pong` | both | Keep-alive |
| `error` | server→client | Error notification |

### Error Codes

| Code | HTTP | Description |
|------|------|-------------|
| `INVALID_PAYLOAD` | 400 | Malformed request body |
| `INVALID_FORMS` | 400 | Invalid Spindle Lisp syntax |
| `INVALID_SIGNATURE` | 401 | Ed25519 signature verification failed |
| `FORBIDDEN` | 403 | Token invalid, expired, or insufficient scope |
| `PLAN_NOT_FOUND` | 404 | Plan does not exist |
| `PLAN_ARCHIVED` | 410 | Plan has been archived |
| `VERSION_CONFLICT` | 409 | `expected_version` does not match current max for task (CAS failure) |
| `MISSING_EXPECTED_VERSION` | 400 | Versioned forms (`claim-v*`/`unclaim-v*`) submitted without `expected_version` |
| `RATE_LIMITED` | 429 | Too many requests |

### Capability Scopes

| Scope | Value | Permissions |
|-------|-------|-------------|
| `read` | 0x00 | GET /log, WS connect |
| `append` | 0x01 | read + POST /append |
| `admin` | 0x02 | append + GET /metrics, POST /archive |

---

## Concurrent Claim Safety Contract

These guarantees are **hard dependencies** for `hence spawn` concurrent multi-agent claims (REQ-005.17). They ensure the first-in-log winner rule and Lamport clock versioning work correctly across agents.

### 1. Read-after-write visibility

A `GET /p/{token}/log` call that follows a successful `POST /p/{token}/append` response MUST return the appended entry. The backend must not serve stale reads from a replica that hasn't received the write.

### 2. Stable monotonic ordering

Each appended entry receives a `seq` number that is strictly monotonic and immutable. The order returned by `/log` must be identical across all clients and must not change after assignment.

### 3. Version CAS (compare-and-swap)

When `POST /p/{token}/append` includes an `expected_version: N` field and the forms contain versioned literals for task T (`claim-vN-{T}-by-*` or `unclaim-vN-{T}-by-*`):

- The backend computes M = max(all `claim-vX-{T}-by-*` and `unclaim-vX-{T}-by-*` versions in the log).
- If N = M + 1: the entry is accepted (HTTP 200).
- If N ≠ M + 1: the entry is rejected with `{ "error": "version_conflict", "current_max": M }` (HTTP 409).

**Enforcement:** If submitted forms contain versioned literals (`claim-v*` or `unclaim-v*`) but `expected_version` is absent, the backend MUST reject with `{ "error": "missing_expected_version" }` (HTTP 400). Appends containing only unversioned forms (e.g., `completed-*`, `failed-*`) are accepted without `expected_version`.

**Trace:** REQ-005.17, REQ-005.4

---

## Local Caching (Future)

For offline-first support:

```bash
hence next https://hence.run/p/abc123 --offline
# Uses cached log, queues writes for sync
```

**Not in scope for initial implementation.**

---

## Test Scenarios

### Equivalence Tests

Run `tests/remote-equivalence.sh` to verify local and remote plans produce identical reasoning:

```bash
./tests/remote-equivalence.sh
# Creates hosted plan, runs commands against both, compares outputs
```

Tests:
- `hence next` - same conclusions
- `hence status` - same conclusions
- `hence assign` - same assignments
- `hence board` - same board view
- `hence explain` - same derivation chains
- Mutation: `complete` then `next` - same state transition

### TEST-004-001: Create and Use Remote Plan

```bash
# Create
hence new
# → https://hence.run/p/abc123

# Use
hence assert https://hence.run/p/abc123 '(given task-design)'
hence next https://hence.run/p/abc123
# → ready-design

hence complete https://hence.run/p/abc123 design
hence next https://hence.run/p/abc123
# → ready-impl
```

### TEST-004-002: Upload Local Plan

```bash
echo "(given task-a)" > test.spl
echo "(normally r1 task-a ready-a)" >> test.spl

hence new test.spl
# → Uploaded 2 claims to https://hence.run/p/abc123

hence next https://hence.run/p/abc123
# → ready-a
```

### TEST-004-003: Multi-Agent Coordination

```bash
# Agent 1
hence claim https://hence.run/p/abc123 design

# Agent 2 (different machine)
hence next https://hence.run/p/abc123
# → design (in-progress by agent1)

# Agent 1
hence complete https://hence.run/p/abc123 design

# Agent 2
hence next https://hence.run/p/abc123
# → ready-impl
```

---

## Error Handling

| Error | CLI Response |
|-------|--------------|
| Invalid URL | "Not a valid hence.run URL" |
| Expired token | "Capability expired. Request new URL from plan owner." |
| Insufficient scope | "This URL doesn't have append permission." |
| Network error | "Cannot reach hence.run. Use --offline or check connection." |
| Signature rejected | "Signature verification failed. Check your identity." |

---

## Trace Links

- CON-004: hence.run API Contract (in hence-run/worker)
- TEST-004-*: Integration tests
- REQ-003: hence CLI evaluation (validates remote plans work)
