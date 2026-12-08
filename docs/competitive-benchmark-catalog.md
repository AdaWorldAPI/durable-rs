# Competitive Benchmark Catalog — EXO-554 Foundation

Purpose: a benchmark *catalog* (what to measure, how, and under which execution posture), explicitly not a superiority claim. Per EXO-554: separate **resident** (in-process, no durability) from **durable** (crash-recoverable) benchmarks; no cross-posture comparisons presented as wins.

## 1. Postures

| Posture | Definition | Examples |
|---|---|---|
| Resident | In-process execution, no replay/recovery contract, state in memory | raw tokio actors, direct function calls, in-memory queues |
| Durable | Execution recoverable after process/host crash via persisted history or version basis | duroxide-pg 0.1.34 (Microsoft reference, R0), Azure DTF, Temporal-style, native DR basis (when physical persistence evidence lands) |

## 2. Workload catalog

| ID | Workload | Measures | Posture applicability |
|---|---|---|---|
| B-01 | Sequential activity chain (depth 1/10/100) | orchestration overhead per hop, history I/O amplification | both; R0 e2e has direct equivalents (`df.seq`, nested loops) |
| B-02 | Fan-out/fan-in (width 10/100/1000) | parallel scheduling, join correctness, history contention | both; R0 `df.join`; native FanOutTask |
| B-03 | Timer/sleep ladder | timer fidelity, wake latency | durable only (resident trivially differs in kind) |
| B-04 | External-event ping-pong | signal latency, race correctness | durable only; R0 `df.signal`/`df.race` e2e |
| B-05 | Crash-during-activity | recovery time, at-least-once effect count, ack idempotency | durable only; procedure in d2-independent-upstream-review.md §D2 |
| B-06 | pgbench alongside runtime | interference footprint on OLTP | both, run against PG 17.6 sandbox instance |
| B-07 | Replay-from-history | time-to-reconstruct, re-derivation fidelity vs stored history | durable only; compares Microsoft explicit history vs native re-derivation — the ruling's core comparison |

## 3. Harness & fairness rules

- Same host, same PostgreSQL build (17.6 source build available in-sandbox), same connection budgets where the runtime exposes them (pg_durable BGW: management=6, duroxide=10, user=10 — OBSERVED in worker log).
- Resident baselines must not be reported against durable ones in a single ranking table; only within-posture scaling (e.g. B-02 width scaling) may be compared side-by-side, labeled.
- R0 numbers come from the sandbox receipts (receipts/r0/); any Azure-side numbers are UNVERIFIED until run under an authorized environment — none are quoted here.
- No paid deployments; BLOCKED-with-prerequisites applies to any workload requiring cloud services (exact prerequisites: Azure storage account, deploy rights — not requested).

## 4. Current status

Catalog only. Status of executable entries (all R0-side, receipts/r0/):
- B-01/B-02 equivalents: covered by the pg_durable E2E catalog (59/88 PASS in the default server phase; the other 29 require dedicated phases or external HTTP, see receipts/r0/e2e-results.txt).
- **B-05 executed 2026-12-08:** kill -9 of the postmaster mid-orchestration; instance recovered to `completed`; the already-committed effect (INSERT) was not re-executed — exactly one observable effect (receipts/r0/crash-baseline-b05.txt). This is the Microsoft-side baseline the native #1993 line must be compared against.
- **B-06 executed 2026-12-08:** pgbench 4-client prepared, 8000 tx: 7129 tps idle vs 7708 tps under a concurrent 50-activity orchestration — no measurable interference at sandbox scale (2 vCPU) (receipts/r0/pgbench/).
- B-07 pending (needs native-side next-gate evidence).

Native-side entries remain PROPOSED until the next-gate evidence (sealed source persistence/route log, post-restore reconstruction) lands.
