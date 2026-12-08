# Work-steal / work-claim ledger — D-DUR-0/1 (EXO-549)

Ledger of OBSERVED work-distribution (fetch/lock/ack/abandon) semantics, with
receipt pointers. Sources: duroxide@93f5223, duroxide-pg@e54e7cd.
Execution receipts in ../receipts/d0/.

## Queue semantics (duroxide provider contract)

- OBSERVED: work items are fetched with an invisible/lease timeout
  (`fetch_orchestration_item`, `fetch_work_item` returning a lock token);
  ownership is exclusive until ack, abandon, or expiry
  (src/providers/mod.rs trait docs; validated by lock_expiration suite).
- OBSERVED: abandoned items become visible again after a provider-side delay
  (`abandon_orchestration_item(token, delay)`, `abandon_work_item`); lease
  renewal via `renew_*_lock(token, extend_for)`.
- OBSERVED (executed): lock_expiration PG suite — 15/15 pass, incl.
  test_concurrent_lock_attempts_respect_expiration,
  test_worker_lock_renewal_success, abandon-with-delay redelivery
  (receipts/d0/dxpg-m3.log).
- OBSERVED (executed): instance_locking PG suite — 11/11 pass, incl.
  test_multi_threaded_lock_contention and
  test_multi_threaded_no_duplicate_processing — i.e. concurrent claimants never
  process the same item (receipts/d0/dxpg-m2.log).
- OBSERVED (executed): duroxide races_tests + queue_event_tests + replay
  queue-race corpus — 201 replay-engine tests pass; loser-of-race handling is
  deterministic on replay (receipts/d0/42-replay_engine_tests-*.log).

## Ack/fencing semantics

- OBSERVED (executed): atomicity PG suite — 5/5, incl.
  test_lock_released_only_on_successful_ack,
  test_concurrent_ack_prevention, test_ack_work_item_duplicate_rejected
  (receipts/d0/dxpg-m1.log). Ack is atomic and fenced by lock token +
  execution metadata.
- OBSERVED (executed): error_handling PG suite — 7/7 incl.
  test_lock_expiration_during_ack, test_duplicate_event_id_rejection
  (receipts/d0/dxpg-m1.log).

## Fairness / routing

- OBSERVED: capability filtering and tag-based routing partition queues
  (capability_filtering suite 18/18 SQLite; PG tag_filtering 12/12 incl.
  test_multi_runtime_tag_isolation, receipts/d0/dxpg-m6.log).
- OBSERVED (executed): runtime_polling_tests 3/3 and worker_reliability_test
  11/11 (standalone) — polling loops claim work without duplication under
  multi-worker registration.
- UNVERIFIED: cross-provider work-stealing balance under skewed load
  (needs the blocked pgbench/stress harness: dxpg stress_tests.rs,
  pg-stress/, pg benchmarks/workloads). No balance claim is made.

## Notation discipline

All items above are OBSERVED-from-execution where a receipt file is cited;
OBSERVED-from-source where a file/line is cited; nothing here is INFERRED
beyond the single marked UNVERIFIED entry.
