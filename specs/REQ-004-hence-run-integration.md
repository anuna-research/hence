# REQ-004: Hence.run Integration

## Overview

Enable `hence` CLI to work with hosted plans on hence.run, using capability URLs instead of local file paths. All existing subcommands work unchanged — the CLI detects URL vs file path and routes accordingly.

**Repository:** `hence` (CLI), `hence-run` (backend)
**Depends on:** hence.run worker API (POST /create, /p/{token}/*)

---

## Implementation Status

| Component | Status | Location |
|-----------|--------|----------|
| URL detection in CLI | PENDING | `main.rkt` |
| `hence new` command | PENDING | `main.rkt` |
| `hence cp` command | PENDING | `main.rkt` |
| `hence ls` command | PENDING | `main.rkt` |
| `hence rm` command | PENDING | `main.rkt` |
| Ed25519 signing for remote append | PENDING | `main.rkt` |
| Local credential storage | PENDING | `~/.config/hence/` |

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

### hence.run Endpoints Used

| Endpoint | Method | Purpose |
|----------|--------|---------|
| `/create` | POST | Create new plan, get capabilities |
| `/p/{token}/log` | GET | Fetch all claims |
| `/p/{token}/append` | POST | Append signed claim |
| `/p/{token}/metrics` | GET | Plan stats (admin only) |
| `/p/{token}/archive` | POST | Delete plan (admin only) |
| `/p/{token}` | WS | Real-time updates |

### Capability Scopes

| Scope | Can Do |
|-------|--------|
| `read` | GET /log |
| `append` | GET /log, POST /append |
| `admin` | All above + /metrics, /archive |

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
