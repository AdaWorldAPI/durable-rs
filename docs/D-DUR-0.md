# D-DUR-0 — Durable execution differential witness

Tracking: [EXO-549](https://linear.app/exo-red/issue/EXO-549/d-dur-0-durable-execution-differential-witness-upstream-baseline).

## Scope
Run serious upstream workloads before writing native machinery. Keep forks unchanged:
- https://github.com/AdaWorldAPI/pg_durable (upstream microsoft/pg_durable)
- https://github.com/AdaWorldAPI/duroxide (upstream microsoft/duroxide)
- https://github.com/AdaWorldAPI/duroxide-pg (upstream microsoft/duroxide-pg)

## Operator brief
1. Resolve exact compatible revisions from pg_durable Cargo.lock and manifests; record fork and upstream SHAs, toolchain, PostgreSQL version, image digest, license and provenance in upstream.lock. Refuse floating revisions in measured runs.
2. Run upstream unit, SQL regression, E2E and restart suites unchanged in an isolated disposable lab. Use upstream scripts/test-e2e-docker.sh --rebuild or documented local runner. Preserve commands, logs, exit codes and environment. No production deployment.
3. Inventory examples/, tests/e2e/, sql/, expected/, benchmarks/ and .agents/skills/pg-durable-sql. Record source path and revision for each fixture. Prioritize ETL/dedup, vector ingestion, parallel SQL, HTTP retries and approval workflows where present. Use synthetic data and controlled HTTP stubs; no real credentials.
4. Run upstream pgbench harness with fixed concurrency, warmups and repetitions; capture completed workflows/s, p50/p99, RSS, persisted bytes, recovery latency and configuration.
5. Extract provider obligations and tests from pinned Duroxide, including atomic acknowledgement, leases/fencing, timers, cancellation, duplicate delivery and replay. Locate formal lease model if present.
6. Audit existing lance-graph-flow, XLOG, temporal fabric, DT64 ClassMethods, lance-context and Thought-git against those obligations with source references. Do not invent parallel primitives.

## Comparison lanes
A: pg_durable/PostgreSQL reference.
A2: standalone Duroxide/PostgreSQL, optionally SQLite if supported at the pinned revision.
B: Duroxide with native provider, only after obligation audit.
C: native flow/XLOG execution with equivalent observable behavior.

Compare identical fixture inputs and canonical outputs, matched durability and fault schedules. Separate orchestration overhead from persistence and business activity cost. Inject process termination before/after commit, duplicate delivery, stale worker acknowledgement and restart. External side effects require explicit idempotency contracts; do not claim exactly-once delivery.

## Gates
- D0: reproducible pinned reference build and actual test receipts.
- D1: runnable workload corpus and baseline measurements.
- D2: provider obligation ledger and native gap audit.
- D3: reviewed minimal native binding plan.
- D4: independent differential correctness and crash-recovery witness.
- D5: source-level SQL compatibility where supported; explicit refusal otherwise.

No production patch before D2 review. No benchmark superiority claim before equivalent durability is demonstrated. This document is a proposal, not a passing witness.
