# D2 native capability matrix — EXO-551

Substrate: AdaWorldAPI/lance-graph@cf1f1a6a23af4005ad9bc21122034a47af9244d9.
Legend: ✅ native capability exists and is source-verified · 🟡 partial analog,
gap named · ❌ no native capability found (search-based absence, not proof of
impossibility).

| Capability (duroxide R1 need) | Native home | Status | Evidence |
|---|---|---|---|
| Append-only event history with unique positions | DT64 append-only route log; supervisor sealed cycles | 🟡 route log is classid routing, not per-instance event history | dt64/src/lib.rs header ("append-only route log from a DR position to a classid") |
| Exclusive work-item lease / lock token | Generation-qualified thought slots; source-generation handles | 🟡 fencing exists; no lease token + deadline tuple | thought-git/src/lib.rs; D-LFA plan |
| Atomic ack (history+queue+metadata in one commit) | Supervisor WAL + single canonical LanceCycleWriter | 🟡 one-writer terminal exists; tx boundary vs TLA ack order UNVERIFIED | D-LFA plan ("sealed cycle_driver owns … WAL and versioned sparse apply"); supervisor/src/lib.rs |
| Lease renewal without shortening | ❌ no wall-clock lease renewal found | ❌ | grep of xlog/dt64/thought-git for fence/epoch/generation hits only data-generation uses |
| Monotonic clock / deadline enforcement | r0 temporal tick probes (witnessed u64 tick lanes) | 🟡 data-time extents, not lease expiry; upstream probe lists unsorted-arrival and no-u64-lane gaps | .claude/board/entries/2026-12-02-r0-temporal-tick-probes.md (12/12 pass) |
| Duplicate-delivery disposition (poison, backoff) | ractor one-for-one supervision, bounded mailboxes, exp backoff | 🟡 liveness machinery, not idempotent disposition semantics | supervisor/src/lib.rs |
| Durable queue with visibility timeout | ❌ none found | ❌ | crate inventory: no queue/durable-mailbox crate |
| Work-item routing / capability filtering | mask-risc lanes, tag routing not found; capability_filtering is a duroxide concern | ❌ | — |
| KV snapshot per execution (O: kv_store) | DR Y-map / LocalMap frames (u8-local ↔ u64-global) | 🟡 per-query map, not durable per-execution KV | xlog/src/lib.rs MidMap; dt64 dr.rs |
| Cancellation / abandon with delay | ❌ none found | ❌ | — |
| Sessions with lock renewal/takeover | ❌ none found | ❌ | — |
| Timers / scheduled delivery | tick lanes give event time, no scheduler | ❌ | r0 temporal probes |
| Resident projections avoiding history reconstruction | thought-git spaces: sparse XOR deltas merged on read, rebase vs W0 | ✅ strongest native capability | thought-git/src/lib.rs ("sparse per-slot XOR deltas over one borrowed base, merged on read … rebase") |
| Replay semantics ("same inputs+code ⇒ same result") | "same admitted method against same sealed version is the replay"; DT64 immutability (BehaviourImmutable, idempotent register) | ✅ class-governed replay native | thought-git/src/lib.rs; dt64/src/lib.rs |
| Single-writer discipline | "lands through the one canonical writer (LanceCycleWriter), never a second one" | ✅ | thought-git/src/lib.rs |
| Independent oracle pattern (reference impl) | thought-git oracle + fixtures (feature `oracle`), squash gate reference | ✅ precedent for oracle-governed conformance | thought-git/src/lib.rs |
| Query/admission layer | XLOG admitted chain queries over mask-risc/quack | ✅ (irrelevant to ack path — no writes) | xlog/src/lib.rs |

## Read of the matrix

- Native strengths cluster around replay integrity (sealed versions, immutable
  methods, single writer, resident projections) — the *read/replay* side.
- The entire *queue/lease/timer* side of the Provider contract has no native
  equivalent yet. INFERRED: a native binding must build queue+lease machinery
  (or adapt an existing one) and can only borrow fencing/replay/resident-
  projection machinery from lance-graph. This matches the D-LFA plan's own
  caution: "Runtime assimilation waits until a validated replay/semantics seam
  exists."
