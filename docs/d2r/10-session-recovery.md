# D2R-10: Session recovery inventory and independent K3 receipt check

Tracking: EXO-552 and EXO-553. Related: EXO-554.

Base: `durable-rs@2058effc41df7c6e4098cea971bf88a0c3595341` (`main`, after merged PRs #7, #8 and #9). Recovery date: 2026-12-09.

This package recovers and reviews evidence; it is not a new execution. **D3 is not approved.** No production code or reference-fork content changed.

## 1. Archive inventory and reconciliation

**OBSERVED:** the supplied recovery ZIP contains 279 entries, of which 277 are files. Its paths were checked before extraction; no absolute or parent-traversal paths were present.

Byte-for-byte comparison against the base revision:

| Archive class | Files | Disposition |
|---|---:|---|
| Already committed, identical | 248 | **COMMITTED**; not copied again |
| Present on both sides, different content | 2 | **SUPERSEDED intermediate exports**; canonical `main` preserved |
| Absent from `main` | 27 | **RECOVERED** into this package |
| **Total** | **277** | |

The two differing files are `receipts/r0/e2e-results.txt` and `receipts/r0/e2e-classification-v2.md`. The archive's `e2e-results.txt` contains an intermediate corrected classification, while `main` preserves the original first-run record. The archive's classification-v2 lacks the later 25+4 reconciliation and several recorded stopping errors now on `main`. Neither archive version overwrites canonical content.

The 27 recovered files comprise:

- 25 original Microsoft K3 files under `receipts/k3-microsoft/`;
- `receipts/r0/e2e-logs/00_requires_shared_preload.log`;
- `receipts/r0/pgbench/summary.txt`.

All 27 were copied without content edits. `receipts/k3-microsoft/recovery-sha256.txt` is newly derived metadata: it records the recovery ZIP digest and the SHA-256 of each original K3 file. It is not an original run receipt.

Other canonical evidence remains **COMMITTED**: R0/R1 pins and receipts, D2-R8 (`08`, `probes/d2r-restart/`, `receipts/d2r8/`) and D2-R9 (`09`, `receipts/d2r9/`). Kimi's independent D2-R8 reproduction remains **INCOMPLETE**: an independent review exists, but no fresh reproduction receipt was exported. Earlier architectural statements remain **SUPERSEDED** only where `docs/d2r/README.md` explicitly says so.

## 2. Independent verification of the recovered K3 evidence

Grades below describe what the recovered artifacts establish. Nothing was rerun in this session.

### 2.1 `k3b-raw`: supported

**OBSERVED FROM RECOVERED RECEIPT:** `recovery-k3b.log` records final status `completed`, effect count `2`, and two rows with the same `k3b-raw` tag at 15:13:28Z and 15:13:58Z.

The same receipt records two executions of `SELECT public.k3_effect('k3b-raw')` with the same instance `70f60025`, `execution_id=1`, and `activity_id=10`, but different workers (`work-0-4600` and `work-1-2d57`). Their timestamps precede the two external-row timestamps by milliseconds. A later orchestration-completion line names the same instance and execution.

`fault-k3b.log` records that the first effect was observed before the postmaster kill; a lock-holder log records an abnormal connection loss. Together these artifacts support the reported conclusion: **in the tested post-effect / pre-activity-return crash schedule, takeover re-executed the activity, duplicated the external effect, and subsequently completed the orchestration.**

This is evidence for that schedule, not a universal exactly-once or at-least-once theorem for every pg_durable failure boundary.

### 2.2 `k3i-idem`: final outcome supported; guard mechanism not independently visible

**OBSERVED FROM RECOVERED RECEIPT:** `recovery-k3i.log` records `completed`, count `1`, and one `k3i-idem` row in the displayed external-table result. `fault-k3i.log` records one effect before the kill.

**UNVERIFIED:** the archive contains no executed SQL transcript or activity re-drive log for `k3i`, and no probe source showing `ON CONFLICT (run_tag) DO NOTHING`. Therefore the final one-row/completed outcome is supported, but the claims that a second activity attempt occurred and that caller-side conflict handling made it a no-op are **not independently demonstrated by the recovered raw artifacts**. They remain summary claims until source or fuller logs are recovered.

### 2.3 `k3a-nocontract`: final outcome supported; constraint path not independently visible

**OBSERVED FROM RECOVERED RECEIPT:** `recovery-k3a.log` records `failed`, count `1`, one `k3a-nocontract` row, and instance `15120ea6` with status `failed`. `timing-k3a.log` agrees on that instance's failed status.

**UNVERIFIED:** no recovered SQL/DDL or server error shows the uniqueness constraint, the replayed insert, or the claimed `app_error`. The final failed/one-row outcome is supported; the precise constraint-violation mechanism remains a summary claim.

### 2.4 Control and strict boundary

`recovery-k3c.log` records the no-fault control as `completed` with count `1`.

The original summary itself marks the strict interval after activity SQL return but before the provider's durable completion record as **UNVERIFIED/BLOCKED**. The recovered artifacts do not lift that status. The demonstrated `k3b` kill is before activity return; it must not be relabelled as the narrower post-return/pre-history-append interval.

The summary's source-grep claim that pg_durable has no built-in external-effect idempotency contract has no recovered grep receipt and is not independently endorsed here.

## 3. Missing artifacts and exact rerun triggers

The archive contains K3 summaries and logs, but not the actual shell/SQL probe source. The following remain **MISSING**:

1. Function/DDL source for `k3_effect`, the external counter schema and each case's constraint or conflict clause.
2. Orchestration definitions and start commands for every case.
3. Advisory-lock holder and fault supervisor source, including exact synchronization and kill placement.
4. Full orchestration-cluster and worker logs; only excerpts are present for `k3b`.
5. Full executed SQL transcripts for `k3i` and `k3a`, plus the k3a uniqueness error.

A rerun is required only for a claim whose missing evidence must be closed:

- To establish the caller-side idempotency mechanism, rerun `k3i` with the constant key and conflict clause visible in the SQL transcript and both activity attempts in the worker log.
- To establish the hard-constraint failure path, rerun `k3a` with DDL, the replayed statement, exact database error and terminal orchestration state.
- To test the strict post-return/pre-completion-record window, a structural hook or equivalent deterministic fault placement is still required; the present experiment does not reach it.

The supported `k3b` result does not need to be rerun merely because the previous sandbox disappeared. If a rerun is nevertheless chosen, preserve the same pins and separate-cluster topology and produce new receipts rather than overwriting these recovered files.

## 4. Comparison boundary

The eventual matrix update must keep these concepts separate:

- **External effect identity:** the key used by the caller or external system to recognize repetition.
- **Durable execution completion:** provider/history evidence that an activity or orchestration completed.
- **Acknowledgement-token idempotency:** repeated acknowledgement does not enqueue another completion; this is a distinct provider contract.
- **Native transactional effects:** mutations committed atomically with their intake cycle.
- **Unknown external outcomes:** a crash after effect execution but before completion evidence, where reconciliation or explicit unknown-outcome handling is required.

B-05 observed a later crash after the insert activity had completed; it did not test this K3 window. The recovered `k3b` evidence fills that specific comparison gap. Caller-side conflict handling in `k3i`, once its mechanism is source-verified, would demonstrate effect identity at the SQL owner—not durable completion or ack-token idempotency.

## 5. Recovery result

The first committed evidence package is therefore: **27 recovered original files, one derived checksum manifest, and this independent receipt review.** The supported K3 facts can update the Microsoft comparison with the narrowing above. D2R-9 §4.3 must not repeat the unverified `k3i`/`k3a` mechanisms as raw observations, and the strict boundary remains blocked.
