# D2R-7: Falsifier run F21–F37 against main

**Run:** 2026-12-08, against default-branch heads. This replaces the INFERRED expectations in `04-falsifiers.md` with observed results.

| repo | head | pin in `00` |
|---|---|---|
| lance-graph | `b5cf25d` (#2328 merged) | `cf1f1a6` |
| rs-graph-llm | `148ec77` | same |
| OGAR | `e1e3734` | same |
| z8run | `aac056b` | same |
| ndarray | `ff082e1` | (for mailbox-lanes) |

**Toolchain:** 1.100.1, the pin of lance-graph and OGAR. Builds use `CARGO_PROFILE_DEV_DEBUG=0`.

**Where the tests live.**
- Falsifiers with no owner test are in `probes/d2r-gate/`. It is a standalone crate that path-depends on the sibling checkouts, the same layout rs-graph-llm uses. Run it from that directory with `cargo test`.
- Falsifiers the owners already cover were run as the owner's test, in the owner's repo.

**Departure from `04` "How to run".** `04` puts tests in the owning repository. Here the probe tests assert today's behaviour, so a falsifier "fires" (the test passes) while the defect is present, and a fix turns it red. Landing tests like that in the owners would pin the defects in their CI. So they stay in durable-rs as probes until an owner decides on each defect.

**Disable runs.** Each disable patched one sibling file. Every patch's anchor was asserted to occur exactly once, the patched run's exit status and `test result:` line were read, and the file was restored with `git checkout`. `git status` was clean afterwards in every sibling.

## Results

| id | claim | result | where | disable run |
|---|---|---|---|---|
| F21 | re-dispatching a `Committed` invocation runs the executor again | **FIRES**: 2 executor calls for one invocation. Control (fresh invocation): 1 | `probes/d2r-gate/tests/gate.rs` | sticky terminal returns `Failed` → **red** |
| F22 | a terminal invocation runs under a different def | **FIRES**: Q's executor ran on P's invocation (`Done`, calls `["P","Q"]`). Control (`Pending` with the wrong def): `Failed`, 0 calls | gate.rs | same disable → **red** |
| F23 | `required_role: None` skips RBAC | **FIRES**: an actor with no roles gets `Committed`. Control (`Some(role)`, role missing): `Failed` | gate.rs | `None` treated as deny → **red** |
| F23 (2026-12-13) | closed by lance-graph #2369 (ACTION-GATE) | the `None` def no longer compiles; explicit `Public` admits a role-less actor; `Restricted` refuses a missing role, an ungranted role, an empty role, another class and another action, each with 0 executor calls; the lawful role and grant commits once | gate.rs `f23_closed_*` | `Restricted` treated as `Public` in `commit_via` → **red** |
| F24 | the daemon has no dedup on the wire id | **FIRES**: the same frame delivered twice runs twice. Control (distinct ids): 1 call each | gate.rs | not run (would need daemon state) |
| F25 | a daemon ack is not acceptance | **FIRES**: a refused frame gets the batch `[acknowledged, sendActionResult]` with `denied: RBAC grant missing`, and 0 calls. Control (allowed frame): acked and executed | gate.rs | not run |
| F26 | a guarded action via the daemon is always refused | **FIRES**: `escalated: MUL block or guard veto` with or without a wire `node`, 0 calls. Control (unguarded): runs. Whether target identity is dropped (`NodeGuid` zeroed) is not observable through `react`; that half stays OBSERVED in source only (A12) | gate.rs | guard value `Some("ready")` → **red** |
| F27 | a re-drive after revocation still executes | **FIRES**: after the role is revoked, the second dispatch runs (count 2). Control (revoked actor, fresh invocation): `Denied`, 0 calls | gate.rs | sticky terminal → **red** |
| F28 | an ungated public path to an executor | **FIRES**. See the census below | census + OGAR's own test | n/a |
| F29 | progress before the first wait is not persisted | **FIRES**: 3 steps ran, then a crash at step 3; 0 saves. Control (run reaching the wait): exactly 1 save | `tests/flow.rs` | save on every `Paused` → **red** (control red too; see note) |
| F30 | crash after the effect, before any completion record, applies the effect twice | **FIRES**: 2 side effects. Control (crash before the effect): 1 | gate.rs | not run |
| F31 | a stored handle resolves to another plan after restart | **FIRES**: the stored `{handle:1, source:5, generation:1}` resolved to a plan over **source 6** in the restarted registry. Control (republish at generation 2): fails closed, "stale lance handle" | flow.rs | plan lookup also checks `source` → **red** |
| F32 | a `MethodRef` is not authority across stores; the digest is | **HOLDS** as the contract states: another store refuses with `ForeignStore`. The digest `f0d35676a55e12929e4419e1b08069b1` is equal in two child processes and the parent. Control: the same store admits | `tests/method_ref.rs`; owner tests `bind_store.rs:1929-1965` | not run (owner tests pin it) |
| F33 | no `ExecPermit`, no DO step | **HOLDS**: an empty permit gives `ActRefusal::Exec(NotPermitted)`; the same call with the real context runs and counts 3 | owner test `lance-graph-mailbox-lanes/tests/population.rs::what_a_bag_run_refuses` | not run (owner test) |
| F34 | a refused row leaves earlier rows in the sink | **FIRES** as documented: after the refusal the sink holds 1 row ("refusal is not atomic") | owner test `lance-graph-pg-row/tests/sink.rs::dead_and_out_of_range_positions_are_refused_as_rows_at_refuses` | not run (owner test) |
| F35 | `pg_gate` reports SKIP as success | **FIRES**: with no PostgreSQL and the variable unset, the run exits 0 and prints `SKIP (PostgreSQL half)`. Control: with `PG_ROW_REQUIRE_PG=1` it fails, exit 101. With a local PostgreSQL 16.15 started and `PG_ROW_REQUIRE_PG=1`, `polyfill_equals_postgresql` **passes** (real parity) | owner test `pg_gate.rs` | n/a |
| F36 | a resume has no wait correlation | **FIRES**: R, minted while the session waited at W1 (its handle says `"task":"w1"`), was sent twice byte-identical. The second copy completed W2 (port `output`). Control (one R): the session stops at W2, still waiting | flow.rs | the node refuses a resume whose `task` ≠ the current task → **red** |
| F37 | provider mismatch refuses explicitly | **NOT RUNNABLE**: no provider field and no refusal type exist (A5, C11) | none | n/a |

**F29 disable note.** The F29 control pins exactly one save. Saving on every step changes the count the control measures, so the control also goes red under that disable. F31's and F36's controls stayed green under their disables.

**How real are the crash falsifiers?** F29 and F30 model the crash inside one process: F29 with a task error that aborts the run, F30 by dropping the invocation. Neither kills a real process. The result follows because nothing writes to storage before the point of the crash, but a real kill-injection test is still owed (`06` §7).

## F28 caller census (closed set: OGAR, rs-graph-llm, z8run, lance-graph at the heads above)

The census searched every `.rs` file for `run_capability`, `on_text_sync` and `handle_submit(` and then read each hit.
- **Three public ungated paths in OGAR.** None takes an actor or an RBAC table, and none calls `commit_via`:
  - `ogar_action_handler::session::run_capability` (`session.rs:277-306`): checks the capability name and binding, then runs the executor;
  - `Session::on_text_sync` (`session.rs:216-240`): calls it for every `Effect::Run`;
  - `ogar_from_schema::action_ws::handle_submit` (`action_ws.rs:512`): binds and executes.
- **Runtime witness.** OGAR's own `hiro_session::sync_convenience_runs_a_repeated_id_once` passes: the executor ran with no gate. The same test shows that OGAR's `Session`, unlike the rs-graph-llm daemon (F24), runs a repeated request id **once**.
- **Production callers outside OGAR in the closed set: none.** rs-graph-llm uses `ogar-action-handler` only as a dev-dependency (tests); its production daemon is gated (`run_gated`). This is a closed negative for this census only.

## What this changes

- **A2, A3, A6, A7, A11–A13, A17, B8, B9, B10–B11, C6, C10 and D4–D6 are now OBSERVED at runtime**, not only in source.
- The gaps G2 (dedup and completion evidence), G3 (daemon), F29 (no save before the first wait), F31 (the handle check compares only generation, not the source of the plan) and F36 (no wait correlation) are reproduced. Each needs an owner decision; none is fixed here.
- F32 confirms the persistable version claim is the binding digest, stable across processes. That is the BindStore component of the replay key.

Nothing in production code was changed.
