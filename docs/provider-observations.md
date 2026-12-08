# Provider observations — D-DUR-0/1 (EXO-549)

Status legend: OBSERVED / INFERRED / PROPOSED / UNVERIFIED.
Sources: dx = duroxide@93f5223, dxpg = duroxide-pg@e54e7cd, pg = pg_durable@52adbdf.

## 1. Provider trait surface (dx/src/providers/mod.rs:1111)

OBSERVED — `trait Provider: Any + Send + Sync` requires:
fetch_orchestration_item, ack_orchestration_item (takes ExecutionMetadata —
metadata-conditioned ack), abandon_orchestration_item(token, delay),
read / read_with_execution, append_with_execution (event_id-conditioned appends),
enqueue_for_worker, fetch_work_item, ack_work_item(token, completion),
renew_work_item_lock(token, extend_for), renew_session_lock,
cleanup_orphaned_sessions, abandon_work_item, renew_orchestration_item_lock,
enqueue_for_orchestrator(item, delay), get_custom_status, plus management/deletion
primitives in providers/management.rs.

## 2. Provider conformance suite (generic, feature `provider-test`)

OBSERVED — dx/src/provider_validation/: 22 modules designed to run against ANY
provider via `ProviderFactory`:
atomicity, bulk_deletion, cancellation, capability_filtering, custom_status,
deletion, error_handling, instance_creation, instance_locking, kv_store,
lock_expiration, long_polling, management, multi_execution, poison_message,
prune, queue_semantics, race_replay, sessions, tag_filtering.
Hook points for fault injection: `corrupt_instance_history`, `lock_timeout`,
`short_poll_threshold`, `get_max_attempt_count`.

Concrete instantiations:
- SQLite: dx/tests/sqlite_provider_validations.rs (234 test fns), run in this lab.
- PostgreSQL: dxpg/tests/postgres_provider_test.rs drives the same suite via
  `duroxide = { version = "0.2.0", features = ["provider-test"] }` (dxpg/Cargo.toml:32).

## 3. Obligations called out by the operator brief

| Obligation | Where established | Status |
|---|---|---|
| Atomic acknowledgement (ack conditioned on execution metadata / fence) | trait signature + validation/atomicity.rs + dxpg tests/orchestration_ack_lease_tests.rs, fetch_lease_regression_tests.rs | OBSERVED (source) |
| Leases / fencing | dxpg/docs/tla/orchestration-leases (TLA+ spec + FIXED/MAIN configs); dxpg tests orchestration_lock_renewal_tests.rs, lock_expiration | OBSERVED (spec + tests) |
| Timers / scheduling | dx timer_tests.rs, schedule_with_retry_tests.rs; pg e2e 24_wait_for_schedule_exec_time.sql, cron-based wait_for_schedule (pg Cargo.toml `cron = "0.13"`) | OBSERVED |
| Cancellation | dx cancellation_tests.rs, cancellation_corner_cases.rs; validation/cancellation.rs | OBSERVED |
| Duplicate delivery / redelivery | validation/queue_semantics.rs, poison_message.rs; TLA config FIXED-redelivery.cfg | OBSERVED |
| Replay / nondeterminism | dx tests/replay_engine/ (19 modules), nondeterminism_tests.rs; validation/race_replay.rs | OBSERVED |
| Sessions | validation/sessions.rs; dxpg session_e2e_tests.rs | OBSERVED |

## 4. Failure & recovery semantics (from source, pending execution witnesses)

- Work item abandon with delay => redelivery after delay (trait docs, mod.rs:1989).
- Orchestration item lock renewal; expired lock => another worker may fetch
  (validation/lock_expiration.rs) — INFERRED from test names/intents, to be
  confirmed by execution in D2 lane.
- Poison-message disposition: validation/poison_message.rs + dx
  poison_disposition_tests.rs.
- pg_durable restart semantics: pg scripts/test-shutdown.sh, test-epoch-race.sh
  and e2e skip-list mark restart-sensitive cases (00_requires_shared_preload,
  54_reconcile_orphans, 78/79 multi-database force-drop/remote-origin) —
  OBSERVED from test-e2e-docker.sh comments.

## 5. Semantics notes

- Event sourcing: history is append-only events; append conditioned on
  execution_id/event_id (append_with_execution) — OBSERVED.
- Ack carries ExecutionMetadata (epoch/execution fencing) — OBSERVED.
- Exactly-once delivery is NOT claimed anywhere; side effects are the caller's
  responsibility (matches brief). dx README language confirms at-least-once
  activity execution with idempotency expectations — OBSERVED.

## 6. Explicit non-goals for D0/D1

No obligation audit of lance-graph-flow / XLOG / temporal fabric / DT64
ClassMethods / lance-context / Thought-git in this scope (that is Claude Code's
D2, which requires this D0/D1 handback). No native provider implementation.
