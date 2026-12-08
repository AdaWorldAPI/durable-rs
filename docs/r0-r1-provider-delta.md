# R0 → R1 Provider Delta — Empirical Source & Checksum Report

Work package: EXO-553 (D-DUR). Evidence grades: **OBSERVED** (verified in this sandbox), **INFERRED** (derived from observed artifacts), **UNVERIFIED** (not reproduced here).

## 1. Identity of the two baselines

| | R0 (integrated reference) | R1 (standalone forks, PR #2 pins) |
|---|---|---|
| pg_durable | 0.2.10 @ 52adbdf | — |
| duroxide | 0.1.30 (crates.io) | 0.2.1 @ 93f52234 (crates.io af9acf22082cd0a22b54b54e9c7a61a8073859251210460f53476930978629c2c) |
| duroxide-pg | 0.1.34 (crates.io bbd3d51000bd6b0433be07bc2f4ba5dd7d8fc4336fc90ff2321f527cd51a3eac) | 0.2.0 @ e54e7cdf (crates.io a4fc0e8c9e4da9f9a400867be31e4df8c16bfadfa120e7863d22ebc34353523d) |
| pgrx | 0.16.1 (via pg_durable Cargo.lock) | — |

**OBSERVED.** R0 sources: pg_durable git clone @ 52adbdf (GitHub), duroxide 0.1.30 and duroxide-pg 0.1.34 downloaded from static.crates.io with `cargo`-User-Agent (plain curl gets 403), SHA-256 verified against index.crates.io metadata. R1 sources: duroxide 0.2.1 and duroxide-pg 0.2.0 from crates.io, checksums verified identically. PR #2's commit pins (93f52234, e54e7cdf) match the published crates.io contents.

**INFERRED.** The R0 line's crates.io 0.1.x series continues to 0.1.32; R0 is pinned to 0.1.30 by pg_durable 0.2.10's Cargo.lock. duroxide-pg 0.1.34's manifest declares `duroxide = "^0.1.29"`, so any consumer resolving fresh today gets duroxide 0.1.32 unless pinned — R0's lockfile is the authority, not the manifests.

## 2. Provider trait comparison (duroxide 0.1.30 → 0.2.1)

**OBSERVED** by full-text diff of the two crates' `Provider` trait definitions and doc comments: the trait is **signature-identical** between 0.1.30 and 0.2.1 (empty code-level diff). Three semantic/documentation deltas in R1:

1. **`read_with_execution` activity-metadata fallback.** R1 documents that the worker reads the full execution history on every activity attempt, including repeated admission deferrals. R0's 0.1.30 docs do not state this; behavior is implementation-level and was not differentially executed here (UNVERIFIED at runtime).
2. **NEW ordering contract.** R1 adds: deferred items must not overtake ready work; order by `visible_at`, then queue ID (also for session/tagged work). No such statement exists in 0.1.30.
3. **NEW ack-idempotency contract.** R1 adds verbatim: *"An earlier acknowledgement committed, but its response was lost — Repeating an acknowledgement with the same token MUST NOT enqueue another completion."* This is a durable-effects guarantee our gate composition relies on; see d2-independent-upstream-review.md.

## 3. duroxide-pg delta (0.1.34 → 0.2.0)

**OBSERVED** by diff of crate sources:

- `migrations.rs`: 562 → 1341 lines (new tables/columns for long-poll and once-fetch pipelines).
- NEW `notifier.rs`: 1583 lines — LISTEN/NOTIFY long-poll support. Disabled by default; requires pool ≥ 2 connections.
- `provider.rs`: 3324 → 3750 lines; adds `fetch_orchestration_item_once` / `fetch_work_item_once` plus long-poll pipeline tests.

## 4. Conformance test inventory

**OBSERVED.** duroxide 0.1.30 ships 19 `provider_validation` modules / 212 test functions; 207 are factory-driven (3 `long_polling` tests take `(provider, Duration)` directly and were excluded from the factory runner; `poison_message` has 0 test fns). duroxide 0.2.1 ships 20 modules — the addition is `race_replay`.

**OBSERVED (executed in this sandbox, receipts/r0/):**
- duroxide 0.1.30 full test suite: **48 suites PASS** (incl. `sqlite_provider_validations` 219 tests, `replay_engine` 192 tests).
- duroxide-pg 0.1.34 unit tests: **38 PASS**.
- duroxide-pg 0.1.34 Provider conformance vs embedded PostgreSQL 16.2: **207 / 207 PASS** (generated factory runner `~/r0/pgconform`, per-schema isolation via `schema_name` in `ProviderConfig`, lock_timeout 30 s, short_poll_threshold 500 ms).
- pg_durable 0.2.10 integrated on PostgreSQL 17.6 built from source: extension builds (`cargo pgrx package` via repo Makefile), loads under `shared_preload_libraries`, background worker starts, `df.validate_installation()` = t; E2E SQL catalog results in receipts/r0/e2e-results.txt.

## 5. Version-specific compatibility matrix

| Component | Verified with | Notes |
|---|---|---|
| duroxide 0.1.30 | Rust stable, tokio, sqlx | conformance vs embedded PG 16.2 PASS |
| duroxide-pg 0.1.34 | PG 16.2 (embedded), PG 17.6 | unit + conformance PASS on both |
| pg_durable 0.2.10 | **PostgreSQL 17 & 18 only** (Makefile rejects pg16: "unsupported PostgreSQL major '16'") | pgrx 0.16.1; requires `shared_preload_libraries='pg_durable'`; background worker connects via TCP (needs `listen_addresses` set) |
| duroxide 0.2.1 / duroxide-pg 0.2.0 (R1) | sources/checksums acquired | not executed in this sandbox |

## 6. Which R1 observations legitimately inform R0

R1 is a fork family, not an upgrade of R0. Under Jan's immutability ruling, R1's *contracts* are admissible evidence about what a Microsoft-grade durable provider must guarantee; R1's *code* is not admissible as R0 behavior:

- Admissible against R0: the ack-idempotency contract (§2.3) and no-overtake ordering (§2.2) — these are stated guarantees a provider behind our `CapabilityExecutor` gate must satisfy, and they are testable against R0's 0.1.30 implementation via the conformance suite (dedup/replay modules cover parts; the exact lost-ack-response scenario is UNVERIFIED against 0.1.30).
- Not admissible: notifier.rs behavior, `*_once` fetch paths, long-poll defaults — R0 code does not contain them; claiming them for R0 would be a mechanism conflation the ruling forbids.
