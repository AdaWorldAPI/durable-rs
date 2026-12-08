# Workload catalog — D-DUR-0/1 (EXO-549)

All entries OBSERVED from source trees at pinned revisions (see upstream.lock).
`pg` = pg_durable@52adbdf, `dx` = duroxide@93f5223, `dxpg` = duroxide-pg@e54e7cd.

## Substantial application examples (pg_durable/examples/)

| Workload | Path (pg) | What it exercises | Upstream deps |
|---|---|---|---|
| Invoice approval (human-in-the-loop) | invoice-approval/sql/01..11 | df.start orchestration, df.http to Azure Function, df.wait_for_signal('approval',300) human gate, df.sleep timers, cancel, explain | Azure Function (function-app/), psql |
| Audio roundtrip | audio-roundtrip/sql/01..07 | speech->text->verify workflow entirely in SQL | Azure speech/cognitive services scripts |
| Azure Functions chunk ingestion | azure-functions/ | df.http() call to HTTP-triggered function, token-aware chunking, store chunks in PG | deployed Azure Function |
| HTTP domain allowlist tests | azure-http-domains/ | df.http() against every Azure domain suffix in restricted-mode allowlist | real Azure resources (NOT runnable in lab) |
| Operational scenarios | operational-scenarios/01..04 | autovacuum blocked, bloat, wraparound risk, un-vacuumed tables (README warns scripts are illustrative) | none |

Note: azure-http-domains provisions REAL Azure resources — excluded from lab runs (no credentials policy).

## Benchmark harness (pg/benchmarks/)

- README.md: pgbench-based closed-loop harness, workloads sql/http/http-multipart
  (benchmarks/workloads/{sql,http,http-multipart}.sql), runner benchmarks/run.py
  (Python stdlib; warmups, repetitions, local HTTP target, JSON results).
- Requires: built+installed pg_durable, running worker, PG17+ psql/pgbench,
  pg_durable.http_security='unrestricted' for HTTP lanes (dev only).
- LAB STATUS: BLOCKED in this sandbox (no pgrx/Postgres 17/docker). Harness is
  inventory-only here; commands recorded for a capable runner in scripts/.

## SQL regression / E2E corpus (pg)

- tests/e2e/sql/: 90+ numbered SQL scenarios (core primitives, conditionals,
  loops, variables, HTTP+SSRF 06, signals/waits, join races, loops-in-races,
  connection limits, multi-database lifecycle 75-88, http origin 79/80...).
- tests/e2e/run.sh + shapes/{runner.py,manifest.json}: shape-based runner.
- scripts/test-e2e-docker.sh: fixed-config Docker runner (skip-list of
  restart/TLS/multi-db cases handled by test-e2e-local.sh); scripts/test-unit.sh,
  test-upgrade.sh, test-shutdown.sh, test-epoch-race.sh; expected/ directory with
  regression expected outputs.
- LAB STATUS: BLOCKED (requires docker or local PG17 + pgrx install).

## Duroxide examples (dx/examples/) — runnable standalone (SQLite)

hello_world.rs, fan_out_fan_in.rs (parallel activities + aggregation),
delays_and_timeouts.rs, timers_and_events.rs, metrics_cli.rs,
with_observability.rs. All use SqliteProvider; run with `cargo run --example <name>`.

## Duroxide test corpus (dx/tests/) — runnable standalone (SQLite)

Provider conformance: provider_atomic_tests.rs (acks after terminal event,
atomicity), sqlite_provider_validations.rs (234 tests: provider contract
validation), provider_stress_test_validation.rs.
Runtime semantics: replay_engine/ (19 files: nondeterminism, queue races,
history corruption, cancellation, partial completion...), cancellation_tests.rs,
cancellation_corner_cases.rs, races_tests.rs, recovery_tests.rs, timers via
timer_tests.rs/schedule_with_retry_tests.rs, versioning, poison messages,
shutdown, worker reliability, e2e_samples.rs (36), session_e2e_tests.rs.

## Duroxide-pg test corpus (dxpg/tests/) — needs PostgreSQL (DATABASE_URL)

postgres_provider_test.rs (6), regression_tests.rs, orchestration_ack_lease_tests.rs,
orchestration_lock_renewal_tests.rs, fetch_lease_regression_tests.rs,
migration_policy_tests.rs (20), long_poll_tests.rs (40), e2e_samples.rs (36),
session_e2e_tests.rs (24), stress_tests.rs, continue_as_new_stress_tests.rs,
deadlocks/, concurrent_migration_tests.rs, execution_pruning_tests.rs,
worker_progress_tests.rs, kv_snapshot_regression_tests.rs, entra_live_test.rs
(Azure Entra — excluded, needs real Azure), native_tls_regression.rs.
Stress dirs: pg-stress/, scripts/measure-server-performance.sh,
bench-secondary-indexes.sh.

## Formal specifications (dxpg/docs/tla/orchestration-leases/)

TLA+ spec with configs: FIXED-{abandon,deadline-publication,redelivery,
release-race,safety,strict-clock,strict-validation}, MAIN-{consumption,
deadline-publication,deadlock-abandon,...}. This is the formal lease model —
the provider obligation source for gate D2 handoff.

## Priority mapping (brief §6)

ETL/dedup -> invoice-approval + azure-functions (chunk ingestion).
Vector ingestion -> pg README §"Vector embedding pipelines" (no checked-in
example found — INFERRED gap; only README mention).
Parallel SQL -> fan_out_fan_in, pg 04_parallel e2e shape.
HTTP orchestration/retries -> pg 06_http_and_ssrf.sql, 72/73/75 endpoint
catalog/http/sink, benchmarks http workloads.
Timers -> dx timers_and_events, pg 24_wait_for_schedule_exec_time.sql.
Human approval -> invoice-approval wait_for_signal.
