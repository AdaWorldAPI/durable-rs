# K3-equivalent on the R0 Microsoft reference — external effect duplication (2026-12-08, D2-R9)

**Question.** D2-R8 K3 showed an external effect duplicated after a worker kill between the effect and
its completion record on the native composition. Is the same failure mode present on the pinned R0
reference (pg_durable 0.2.10 on PostgreSQL 17.6, duroxide 0.1.30)?

**Short answer: yes — with receipts.** An activity whose SQL is in flight at postmaster kill is
**re-driven at takeover** (at-least-once activity execution). An external, non-transactional effect
committed by that activity is **duplicated** on re-drive unless the effect itself carries an
idempotency contract.

## Setup

- Orchestration cluster: pg_durable 0.2.10 on PostgreSQL 17.6 source build (`~/pg17`, port 55437),
  standard phase config, `shared_preload_libraries='pg_durable'`, `enable_superuser_instances=on`.
- External effect target: **separate** PostgreSQL cluster (`~/pgdata-counter`, port 5599), table
  `effect_counter(id serial, run_tag text, ts timestamptz)`. The effect insert runs through
  `dblink` from inside the activity — committed independently of the orchestration database's
  history, i.e. genuinely non-transactional relative to the orchestration.
- Deterministic fault: the activity performs the external insert and then blocks on
  `pg_advisory_lock(727272)`, held by an independent session. The kill is placed **after the
  external effect is observable in the counter cluster and while the instance is still `running`** —
  provably between effect commit and activity return. No sleeps place the fault.
- Fault action: `kill -9` of the postmaster (same failure domain as B-05). Orphaned
  `pg_durable_worker` and shm cleaned before restart.

## Runs (all OBSERVED; logs in this directory)

| run | effect guard | fault | instance status | effect count | verdict |
|---|---|---|---|---|---|
| k3c-control | none | none | completed | 1 | control: one drive, one effect |
| k3a-nocontract | unique constraint on run_tag (harness guard) | kill after effect | **failed** | 1 | re-drive hit the constraint → app_error; orchestration failed. No exactly-once either way |
| k3i-idem | `ON CONFLICT (run_tag) DO NOTHING` (caller-side idempotency contract) | kill after effect | **completed** | 1 | re-drive no-oped; exactly-once effect **and** completion |
| k3b-raw | **none** (constraint dropped) | kill after effect | **completed** | **2** | **external effect duplicated on re-drive — the K3 failure mode reproduced on R0** |

## Mechanism (OBSERVED in `~/pgdata-pg17/logfile`)

Takeover **re-executes the interrupted activity**; the pre-kill execution produced no durable
completion, so replay cannot tell "done" from "lost". k3b log lines: activity
`SELECT public.k3_effect('k3b-raw')` executed by `work-0-4600` at 15:13:28Z and again by
`work-1-2d57` at 15:13:58Z (same instance `70f60025`, same `execution_id=1`); both inserts
committed (rows 8 and 9); instance completed at 15:14:04Z.

## Grades

- Re-drive at takeover, duplication without a guard, exactly-once with a caller-side contract:
  **OBSERVED** (this experiment).
- pg_durable provides no built-in external-effect idempotency contract (`grep -ri idempot
  ~/r0/pg_durable/src`: only internal guard idempotence): **OBSERVED**.
- The strictly-after-activity-return / before-completion-record boundary (a kill inside the BGW
  between SQL return and history append) is **UNVERIFIED/BLOCKED** — not placeable without a hook
  in production code, same as on the native side. The re-drive evidence shows why it matters: the
  completion record is the only thing that would prevent re-drive, and at kill time it does not
  exist.

## Comparison to D2-R8 K3 (native witness)

| | native K3 (Claude, PR #8) | R0 k3b-raw (this experiment) |
|---|---|---|
| killed process | worker embedding the Lance writer | PostgreSQL postmaster; BGW orphaned then replaced |
| re-drive | supervisor re-runs the effect phase | takeover re-executes the activity |
| effects observed | 2 | **2** |
| completion | none recorded (G6) | recorded after re-drive (`completed`) |
| with caller-side idempotency | not tested there | **exactly-once, completed** |

**Conclusion for the matrix:** nontransactional external effects are **at-least-once on both
stacks** absent an idempotency contract. The difference between the stacks is not duplicate-delivery
behaviour but *what carries the contract*: R0 gives the caller a place to put it (the activity SQL
itself, as k3i shows); the native composition as witnessed has no effect-completion mechanism at
all (G6). This is the same gap the R1 ack-token contract specifies ("repeating an acknowledgement
with the same token MUST NOT enqueue another completion", docs/r0-r1-provider-delta.md §3).
