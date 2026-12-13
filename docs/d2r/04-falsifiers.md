# D2R-4 — Independent falsifiers and negative controls

**Status:** run 2026-12-08 against main; results in `07-falsifier-run.md`, which supersedes the INFERRED expectations below. Originally PROPOSED and not run. Each expected outcome on current heads is INFERRED from the ledger rows cited (`docs/d2r/00-evidence-ledger.md`, pins in its table).
**Numbering:** F1-F8, F9-F14 and F15-F20 already exist in `d2-falsifiers.md`, `d2-compliance-pushdown.md` and `d2-correction-falsifiers-gaps.md`. New ids start at F21.
**Overlap, stated once:** F17 (admitted is not landed) and F18 (handles across restart) exist already. F30 and F31 here test narrower, different points. F19 (IAM at execution) exists. F27 tests the re-drive case that F19 does not name (A2, A6).
**Control rule:** each falsifier carries a paired negative control. A falsifier that cannot stay silent on the control is vacuous and is deleted.

Shorthand: `LG`, `RGL`, `Z8`, `OG` are the ledger pins. "Red" means the falsifier's assertion fails on the code under test.

---

## F21 — Duplicate effect on re-dispatch of a Committed invocation
- **Claim:** dispatching an already-Committed invocation again runs the handler again (A2, A6).
- **Setup:** `graph-flow-action::dispatch_via` with `GatedOgarHandler` over a counting `CapabilityExecutor` (A8, A16). One invocation built `Pending`, dispatched once, so its state is `Committed` (A1).
- **Action:** dispatch the same invocation a second time. Count calls at the executor seam.
- **Expected on current heads:** executor count is 2. A2 returns the sticky state before RBAC/guard/MUL; A6 calls `handle` whenever the state is `Committed`. No dedup point exists (A4, A17).
- **Negative control:** a fresh `Pending` invocation dispatched once gives count 1 (A6, A8).
- **Red when:** the second dispatch leaves the count at 2. Green only if a dedup or landed check refuses the second run.

## F22 — Def swap on a terminal invocation
- **Claim:** the def-match is skipped for a terminal invocation, so a different def runs on it (A2, A7).
- **Setup:** invocation for predicate P taken to `Committed`. A second `ActionDef` Q and a handler whose `capability` is `self.capability == action.predicate` for Q (A7; `RGL:graph-flow-action-ogar/src/lib.rs:96-100`).
- **Action:** `dispatch_via` the P invocation with def Q.
- **Expected:** Q's handler runs on P's invocation. The def-match in `commit_via` is not reached (A2, A7). INFERRED.
- **Negative control:** same dispatch with def P selects P's handler and runs it (A7).
- **Red when:** Q's executor call is observed for an invocation whose predicate is P.

## F23 — `required_role: None` skips RBAC
- **Claim:** a def with no required role is never authorized against the actor (A3).
- **Setup:** `commit_via` with a def whose `required_role` is `None` and an actor holding no roles. The unit test at `action.rs:514-534` records the skip as intended parity (A3).
- **Action:** commit once with an actor lacking every role.
- **Expected:** the state is `Committed`; RBAC was not consulted (A3). The hole is OBSERVED, only its reachability from a durable path is INFERRED.
- **Negative control:** a def with `Some(role)` and an actor lacking that role yields `Failed` (A3; `action.rs:359-361`). Corrected 2026-12-08: an earlier version said `Cancelled`, which is the guard refusal.
- **Red when:** the `None` case commits. Green would need a deny-by-default rule or a mandatory role (a policy decision, not made here).
- **Status 2026-12-13: closed upstream.** lance-graph #2369 (ACTION-GATE) made the policy decision: `ActionDef.access: ActionAccess { Public, Restricted(role) }` is required and has no `Default`, so the `None` def no longer compiles. `gate.rs` now carries closure witnesses (`f23_closed_*`) in place of the firing test. The finding above stays as the historical record.

## F24 — Daemon redelivery with the same wire id runs twice
- **Claim:** the `action-ws` daemon has no dedup on the wire id (A13).
- **Setup:** the daemon in `graph-flow-action-ogar/src/daemon.rs` with a counting executor. Two identical `submitAction` frames, same `id`, same action.
- **Action:** deliver the frame twice, as an engine retry would (A13 comment on retry).
- **Expected:** two executions. Each frame builds a fresh `Pending` invocation with `idempotency_key = 0` (A12, A13). INFERRED.
- **Negative control:** two frames with distinct ids run once each, count 2 (A13). This shows the count is per frame and the test counts correctly.
- **Red when:** same-id delivery yields count 2. Green needs dedup keyed on something the daemon does not set today (A12).

## F25 — Daemon acknowledges a frame whose gate then refuses
- **Claim:** an ack does not mean the action was admitted or durably accepted (A11). The ack is built before the gate but sent after it, in the same reply batch as the result.
- **Setup:** daemon with an actor lacking the role for a gated action (A3, A14 fix actor at construction).
- **Action:** submit the frame. Record the ack and the gate outcome with timestamps or order.
- **Expected:** the reply batch holds an ack followed by a result carrying the refusal; the gate yields `Failed` for a missing role (A3). No frame leaves before `react` returns (A11). INFERRED for the combined sequence.
- **Negative control:** an allowed action acks and executes (A11, A8).
- **Red when:** an ack is observed for a frame the gate refuses.

## F26 — Daemon drops target identity; guarded action always Cancelled
- **Claim:** every invocation is built with a zeroed `NodeGuid` and `guard_field_value = None` (A12).
- **Setup:** daemon with two actions on one class: one with a guard, one without. Frames carry a non-zero wire `node`.
- **Action:** submit both. Inspect the invocation passed to the handler and the final states.
- **Expected:** the invocation holds `NodeGuid::new(object_class, 0, 0, 0, 0, 0)`, `cycle = 1`, `idempotency_key = 0`, `trace_id = 0`; the guarded action is `Cancelled` (A12). The wire `node` is used only for class resolution (A12).
- **Negative control:** the unguarded action executes (A12, A8).
- **Red when:** the guarded action is `Cancelled` regardless of the node supplied, or the target identity is absent from the invocation.

## F27 — Re-drive after revocation still executes
- **Claim:** a Committed invocation re-dispatched after the actor's role is removed still reaches the executor (A2, A6).
- **Setup:** actor holds role R, def requires R. Dispatch once (state `Committed`, A1). Remove R from the actor. Dispatch the same invocation again.
- **Action:** count executor calls after each dispatch.
- **Expected on current code:** the second dispatch runs the executor; RBAC is not re-evaluated because A2 returns first (A2, A6). INFERRED.
- **Under the D2R-3 Duroxide-to-Gate shape:** PROPOSED only, no ledger row. If every attempt submits a fresh `Pending` invocation, then A2 does not short-circuit, and the revoked actor is refused (A3, A2). Re-run F27 on that shape once it exists; expected `Cancelled` and zero executor calls on the second attempt. Pass or fail there is unknown.
- **Negative control:** role kept. Both dispatches are authorized, so the state of RBAC does not explain the second run.
- **Red when:** the post-revocation dispatch reaches the executor.

## F28 — Ungated `run_capability` reachable from a public path
- **Claim:** `run_capability` can execute without `commit_via` (A15).
- **First step, a caller census:** list every caller of `ogar_action_handler::session::run_capability` in the closed set `OG` plus `RGL`. Read each call site in full. Until done, reachability is UNVERIFIED (A15). A search result alone is navigation, not evidence.
- **Setup (after census):** call `run_capability` with a matching capability and bound params, no gate in front (A15).
- **Expected:** the executor runs. The body checks only `capability == def.predicate` and binding (A15).
- **Negative control:** the same call through `dispatch_via` with a refusing actor does not reach the executor (A3, A6).
- **Red when:** a public path to the executor exists that bypasses `commit_via`. If the census finds every caller gated, record the result as silent for this census only (a closed negative, not a global one).

## F29 — Crash after admission, before the first persisted pause
- **Claim:** progress made before the first `WaitingForInput` is lost on a crash (B2, B8).
- **Setup:** the z8run `graph-flow` node (`RGL:crates/graph-flow-lance/src/z8run.rs:95-145`) with a graph of three `Paused` steps before a wait, over `PostgresSessionStorage` (B3). Kill the process after step 2.
- **Action:** restart and read session storage.
- **Expected:** no session row for the run. The node saves only at `WaitingForInput` (B8). INFERRED.
- **Negative control:** a run that reaches `WaitingForInput` is saved and resumable (B8, B9). Kill after the wait: the row is present.
- **Red when:** a mid-run kill leaves no record. Green would need a save per step.

## F30 — Crash after effect, before the completion record
- **Claim:** an effect that ran but was never recorded runs again after restart (A17, E5).
- **Setup:** executor that records a side effect, then the process is killed before the invocation is persisted past `Committed` (A17: no landed state). Restart and re-dispatch.
- **Action:** count the side effect.
- **Expected:** the effect is applied twice. No idempotency key reaches the executor and `RestExecutor` sends no request id (A4, A10, A12). Reference engines also state at-least-once activities (E5). INFERRED.
- **Negative control:** a kill before the effect and re-dispatch gives one effect. Count 1 in the control shows the double count in the main case is the re-run, not the test.
- **Red when:** count is 2. This matches F17's gap and does not replace it.

## F31 — Handle aliasing after restart
- **Claim:** a persisted handle number can resolve to a different plan after a restart (B10, B11).
- **Setup:** `LanceRegistry` (`Z8:crates/z8run-lance/src/registry.rs`). Mint handle N, persist it in a session (B7, B8). Restart. Republish the source at the same generation. Mint a different plan first so the counter issues N again (B10: counter starts at 1).
- **Action:** resume the session and resolve the stored handle N.
- **Expected:** N resolves to the new plan. The staleness check compares only the source generation (B10, B11). INFERRED; generation stability across restarts is UNVERIFIED (B11).
- **Negative control:** republish the source at a different generation. The handle fails closed (B7, B10).
- **Red when:** the stored handle resolves silently to another plan.

## F32 — Stale MethodRef after restart or foreign store
- **Claim:** a `MethodRef` is not an authority that survives a restart or another store (C6).
- **Setup:** `lance-graph-dt64` `BindStore`. Mint a `MethodRef` in store S1. Build store S2 (clone, or a fresh process) with the same binding.
- **Action:** `admit` the ref against S2. Then `admit` against S1.
- **Expected:** S2 refuses with `ForeignStore`; S1 admits (C6). The issuer is a process-local `Weak<()>` (C6).
- **Negative control:** same store admits. In addition, the binding digest computed in two separate processes is equal (C5: FNV-1a 128, domain tag `dt64.binding.v1`), so the digest, not the ref, is the persistable version claim (C6).
- **Red when:** a ref from S1 is admitted by S2, or the digest differs across processes for an identical binding.

## F33 — ExecPermit absent means NotPermitted
- **Claim:** the R2IL DO step refuses without a permit (C10, C11).
- **Setup:** `lance-graph-mailbox-lanes::act` with an admitted, routed method (C7, C8) and an empty `ExecPermit { methods: [] }`.
- **Action:** run the DO step.
- **Expected:** `ExecRefusal::NotPermitted` and no write-back (C10, C11).
- **Negative control:** the same call with a permit listing the method runs (C10).
- **Red when:** the DO step runs without a permit, or a refusal still emits an `Intent` (C8). Note that who issues the permit is undecided (C10), so a green result is not a production authorization claim.

## F34 — CellSink partial output before refusal
- **Claim:** a refused row can leave earlier rows and first cells in the sink (D4).
- **Setup:** `pg-row` reader (`LG:crates/lance-graph-pg-row/src/lib.rs`) into a recording `CellSink` (`src/sink.rs`), with a column the contract refuses in a later row (D5: e.g. numeric is `NotAdmitted`).
- **Action:** read the rows. Inspect the sink contents after `Err`.
- **Expected:** the sink holds earlier rows and possibly the first cells of the refused row. The unit has no rollback (D4, D7).
- **Negative control:** a result where every row is admitted gives the full output and `Ok` (D4, D5).
- **Red when:** the sink is non-empty after a refusal and the caller treats it as complete. The crate documents that the sink must discard its own output on `Err` (D4).

## F35 — pg_gate SKIP is not PASS
- **Claim:** without `PG_ROW_REQUIRE_PG`, an unreachable PostgreSQL prints `SKIP` and returns (D6).
- **Setup:** `tests/pg_gate.rs` in pg-row, no reachable PostgreSQL, env var unset.
- **Action:** run the test and read its exit status and its output, not its summary alone.
- **Expected:** exit 0 with `SKIP` printed (D6). INFERRED from the source lines.
- **Negative control:** with `PG_ROW_REQUIRE_PG` set and PostgreSQL still unreachable, the test fails (D6).
- **Red when:** an unreachable PG with the variable set returns success. A green run without PG must be reported as skipped (D6, D8: parity counts were never re-run here).

## F36 — Resume without wait correlation
- **Claim:** a duplicated resume message is applied to whatever wait the session is in (B9).
- **Setup:** the z8run resume path (`RGL:crates/graph-flow-lance/src/z8run.rs:162-188`). A session with two sequential waits W1 and W2. Send resume R once, observe the session advance to W2. Send R again, byte-identical.
- **Action:** inspect which wait the second R was applied to and whether its `input` keys were written into the Context (B9).
- **Expected:** the second R satisfies W2. There is no wait name or sequence in the message (B9). INFERRED.
- **Negative control:** a single resume advances only W1 (B9, B6).
- **Red when:** the duplicate is accepted for W2.

## F37 — Provider mismatch or unauthorized data transfer must refuse explicitly
- **Claim:** an operation whose provider or data-transfer policy does not match must end in a named refusal (this is the intent of F10 and F16, not new there).
- **Setup:** none is possible yet. `ActionInvocation` carries no provider and no actor (A5). The `ExecRefusal` list in the ledger, which ends in an ellipsis, names no provider variant (C11); absence is not established beyond that list.
- **Expected today:** MISSING. There is nothing to run. This entry documents the gap and is not a test.
- **Negative control:** none is defined until a refusal type exists. A control must then show a matching provider passes.
- **Red when (once buildable):** a mismatch produces an empty result, a fallback, or an executor call instead of a named refusal.

---

## How to run (when someone does)

- Nothing here is run by this PR. Every outcome above is INFERRED and may change when the code is run.
- Tests belong in the repository that owns the code under test (`LG`, `RGL`, `Z8`, `OG`), not in durable-rs.
- Fixtures live in the repository. A fixture under `/tmp` is not allowed.
- Each falsifier ships with its negative control as a test in the same file. Run both and report both.
- A disable run must assert that its patch applied (anchor count equals 1) and must read the exit status and the `test result:` line, not only a grep of assertions. A patch that does not apply looks the same as a guard that is not load-bearing.
- Commit before the disable run, then disable, then restore.
- Report any check that did not run as not run. A skipped PG test is a skip (D6).
