# D2 Correction — Cross-Repository Capability Census (EXO-551 D-DUR-2 review)

**Status:** OBSERVED where a repo@commit:path is cited; INFERRED/UNVERIFIED where marked.
**Pins:** rs-graph-llm@148ec77 (2026-12-08), lance-graph@cf1f1a6a (2026-12-08), durable-rs PR #3 head 1a4929a.

## 1. Corrected absence claims

### 1.1 "lance-graph-flow does not exist" — CORRECTED

The D-DUR-2 census verdict was scoped to the lance-graph workspace and is, as a
statement about a crate literally named `lance-graph-flow`, still OBSERVED: no such
crate exists in lance-graph@cf1f1a6. As an architectural verdict ("native
orchestration is absent / starts at zero") it was **wrong**, and is withdrawn.

Flow exists under different names, in a different repository:

| Crate (rs-graph-llm@148ec77) | Role | Source |
|---|---|---|
| `graph-flow` | Stateful graphs, sessions, pause/resume, FanOut, FlowRunner | `graph-flow/src/{lib,graph,runner,storage,fanout}.rs` |
| `graph-flow-action` | kgV `ActionHandler` + `dispatch_via` cold floor (def-match → RBAC → state guard → MUL) → hot path | `graph-flow-action/src/lib.rs` |
| `graph-flow-action-ogar` | `GatedOgarHandler`: OGAR `CapabilityExecutor` behind the hard gate; REST executor behind the same gate (`feature = "rest"`) | `graph-flow-action-ogar/src/lib.rs:97-143`, `rest.rs` |
| `graph-flow-kanban` | Rubicon planning-cycle envelope (outer, per cycle) | `graph-flow-kanban/src/lib.rs` |
| `crates/graph-flow-lance` | graph-flow over the lance-graph fold algebra; z8run node hosting; generation-checked handles | `crates/graph-flow-lance/src/{lib,tasks,z8run,llm}.rs` |
| `crates/template-task`, `crates/episodic-arc-task` | Cognitive Compilation task sets | `crates/` |

`graph-flow-lance` is deliberately **excluded from the rs-graph-llm workspace**
(Cargo.toml comment: it path-depends on the sibling `AdaWorldAPI/lance-graph` and
`AdaWorldAPI/ndarray` checkouts; run it with
`cargo test --manifest-path crates/graph-flow-lance/Cargo.toml`). A workspace-only
inventory of either repository misses this integration — which is exactly what the
D-DUR-2 census did.

### 1.2 Session/orchestration surface actually present (OBSERVED, rs-graph-llm@148ec77)

- `Session { id, graph_id, current_task_id, status_message, context }` +
  `SessionStorage` trait (`graph-flow/src/storage.rs:22-40`).
- `PostgresSessionStorage`: `sessions` table, JSONB context, upsert in a
  transaction (`graph-flow/src/storage_postgres.rs`). Also in-memory, Surreal and
  kanban storage backends.
- Human-in-the-loop: `NextAction::WaitForInput`; z8run node persists a paused
  session and emits a `graph-flow-session` handle on the `waiting` port; a later
  message with that handle + `input` resumes it
  (`crates/graph-flow-lance/src/z8run.rs:1-60`).
- Fan-out/fan-in: `FanOutTask` (parallel children, conservative error policy,
  prefix-isolated context keys, `graph-flow/src/fanout.rs`) and, over lance-graph,
  an `axis` task with a `CoordSpec::MaskSet` coordinate: one member per branch,
  one fold for all branches, reduce = merge along the axis
  (`crates/graph-flow-lance/src/tasks.rs:8-16`).
- Generation-checked handles: `{"$kind":"lance-abi","role":"plan","handle":17,"generation":4,"source":9}`;
  handles fail closed on a newer source generation; nothing but handles crosses
  z8run (`crates/graph-flow-lance/src/lib.rs:15-33`).
- Shared handle registry with z8run-lance (`LanceRegistry` re-exported, not a
  second copy) (`crates/graph-flow-lance/src/lib.rs:55-58`).

### 1.3 What the flow stack itself says is NOT built (OBSERVED, doc-level)

`graph-flow-lance/src/lib.rs` "What is not here": suspension as bytes,
readiness scheduled by loco instead of `GoTo`, folding model output as evidence.
Durable crash recovery across process restarts is **not claimed anywhere** in
rs-graph-llm; resumable sessions (pause → persist → resume) are present, but
that is a weaker property. Distinction kept per the review brief: *resumable
sessions ≠ independently proven durable crash recovery.*

## 2. PostgreSQL polyfill census — completed (lance-graph@cf1f1a6)

Previously the D2 docs cited parity numbers without the integration contracts.
Now OBSERVED in source:

- **Contract** `lance_graph_contract::pg_row` (`crates/lance-graph-contract/src/pg_row.rs`):
  `PgType` (admitted types as `\gdesc` names them), `LaneEncoding`,
  `AbsentAs` (absent = presence 0 ∧ value 0, EXO-294), the single spelling
  function `write_cell`. A type the lane cannot reproduce (e.g. timestamptz) is
  **refused, never approximated**.
- **Reader** `crates/lance-graph-pg-row/src/lib.rs`:
  - `Reader::open` / `open_selected`: ONE DT64 check per table
    (`borrow_all_present_bound` / `borrow_all_selected_present_bound`, the #2147
    D-QSP-VROW path), then bound lanes + presence planes + `LiveSource` live plane.
    No `ClassView` consulted after bind.
  - `keep_where` / `count_where`: a Quack `Filter`, three-valued via
    `Filter::sql_where`, lowered by quack, executed by mask-risc. The crate
    "builds programs and never evaluates a predicate itself".
  - `rows_at` (issued bag, list order) / `rows_in` (kept mask, ascending).
  - `read_bag`: join as a **virtual tuple bag** — one position list per side,
    aligned by index; the bag is never built; outer-join missing side = −0 on
    every column. Caller supplies positions and present planes and is checked.
  - Refusals: `PgRowRefusal::DeadPosition` (dead positions refused by every
    read; every WHERE intersected with the live plane), `LaneKind` (strided and
    64-bit lanes refused, reconciliation C8).
- **CellSink** (`crates/lance-graph-pg-row/src/sink.rs`): streaming cell writer,
  one reused buffer, no `String` per cell; same refusal rules as materializing
  reads; a refusal may arrive after earlier rows reached the sink (all-or-nothing
  is the sink's own discipline).
- **Harness** `crates/pg-parity-harness`: drives real `psql` (PostgreSQL 16.15
  gate per EXO-371), compares final result sets only, as multisets (ORDER BY →
  ordered), plus column types and SQLSTATE; holds no execution path; reports no
  timings; skips cleanly without a server.
- Open per EXO-371/EXO-367: issuer of join positions (EXO-329), outer-side
  present-plane origin (D-REGC-4), deletes (D-REGC-3, `LiveSource` standing in),
  ORDER BY, aggregates beyond COUNT(*), client protocol/pgwire.

Reuse at durable continuation boundaries: `read_bag` + versioned bindings are the
natural carrier for virtual tuple bags across a provider continuation, **but**
borrowed pointers/generation-checked process-local handles must not be assumed to
survive restart — only the witnessed positions/version references may travel (see
d2-correction-falsifiers-gaps.md).

## 3. Method polyfills and polyfill_family — corrected

- The review brief asked to include the "existing polyfill_family contract".
  **Current authority: it was withdrawn.** PR #2315 added
  `lance_graph_contract::polyfill_family` (CORE 0xFFFF / ONNX 0xFFFE / TFLITE
  0xFFFD, `admit`, `compose`, `FamilyRefusal`) and was **reverted 2026-12-05**
  (owner request; `.claude/board/LATEST_STATE.md`, `docs/architecture/classid-classview-classmethod-reconciliation.md` §7).
  Treating `polyfill_family` as existing contract would be stale evidence.
- What exists instead (OBSERVED): DT64 BindStore carries **bound polyfill lenses**
  per class (`crates/lance-graph-dt64/src/lib.rs:135-160, :809` — "The bound
  polyfill lenses, by lens classid (D6)"); the polyfill vocabulary is one meaning
  surface; algebra methods are agnostic of who computes them; `BehaviourImmutable`.
  F000 polyfill words are the inspectable vocabulary (r2il `binding.rs`), NOT the
  hot path; execution is the consumer's prepared mask-risc program (EXO-289 rules:
  zero copy, SIMD stride, late materialisation, no allocation on the accepting
  path, polyfill only).
- Durable-Functions mapping (PROPOSED, not yet audited): method polyfills as
  orchestrated durable activities maps naturally onto the ON×WHEN×DO method
  contract (`MethodBinding`, EXO-332) — ON applicability, WHEN guard (currently
  two-valued; three-valued blocked on the validity-plane decision per EXO-289),
  DO admitted operation — with graph-flow as the orchestration envelope. This is
  the D3 investigation target, not a D2 conclusion. Azure Durable Task Framework
  / Durable Functions in PostgreSQL (Microsoft blog, 2026) remain the external
  semantic reference; durabletask repo = reference oracle, same role as DuckDB
  for SQL.

## 4. lance-graph PRs #2322 / #2323 / #2327 (OBSERVED via GitHub API, 2026-12-08)

| PR | Title | State |
|---|---|---|
| #2322 | test(codegraph): EXO-548 KAF-1 certified-reuse witness | **merged** 2026-12-07 |
| #2323 | test(codegraph): cover false KAF-1 oracle outcomes | **merged** 2026-12-07 |
| #2327 | EXO-547 / D-COGFLOW-0: admitted view terminal — store-issued method, caller-held reference basis | **open**, head 66525e79 |

#2326 (merged, ancestor of cf1f1a6) is the EXO-547 view-facing admission delta.
The D-COGFLOW-0 line (admitted view terminal over virtual tuple bags) is active
work directly adjacent to the durable-continuation question; coordinate there,
do not duplicate.

## 5. Linear authority read (2026-12-08)

- **EXO-332** (DECISION): three constructors `identity[index].key`,
  `identity[index].value`, `identity[key].value`; ordinal register; the join is
  the **last** step ("ruler held against a stack", `borrow_all` before anything
  is joined); a query is a compile-time class method calling into a register.
  BindStore is the registry (D-DT64-7).
- **EXO-254** (DECISION): Quack **is SQL** at `F4__`; no left side = global/local
  pattern ("localhost"); a left side (`domain:appid`) is required **only to
  delegate** — this is the existing behaviour-addressing seam for remote/external
  execution targets. Nothing moves.
- **EXO-289** (shared DO design): F000 = folds only, never writes/calls; writes,
  lifecycle, transactions, external calls classified by one shared `EffectClass`
  and handed to the gate as `ActionInvocation` via `commit_via`. "An F000 word
  is a fold over a population. It never authorizes a write, an ordered lifecycle
  step, or a commit-stage effect." (zammad-rs `effects.rs:3-9`).
- **EXO-291** (open): is `commit_via`+`ActionInvocation` the only carrier for
  external calls? Call-parameter channel missing (17 OGAR ActionDefs refused).
  Not ruled.
- **EXO-494** (ROSETTA S4): authorize → stage → precondition → commit → witness
  contract unspecified; "governed action = pieces exist, not composed".
- **EXO-506** (ROSETTA O4, VERIFIED-IN-CODE): `ActionState::Committed` is set
  **before** the effect runs; no piece distinguishes admitted / effect-ran /
  landed-as-version; `idempotency_key` not tied to a landed version;
  `commit_via` lets `required_role: None` through
  (`ISS-SIX-DECISIONS-NOT-EXECUTED-ACTION-GATE`). **Re-verified independently at
  lance-graph@cf1f1a6: `crates/lance-graph-contract/src/action.rs:343-358` —
  the RBAC check is inside `if let Some(required_role)`; `None` skips it.**
- **EXO-206** (operator ruling): reader authorization is independent of semantic
  binding; the read boundary checks **current IAM at execution time**; equal
  scope ids + passing `Guards::check` are not proof of present permission. No
  DT64/Quack read path calls IAM today (verified at a546911; not re-verified at
  cf1f1a6 — UNVERIFIED for HEAD).
- **EXO-371 / EXO-367**: pg-row polyfill authority (§2); path to D-QSP-M1; writes
  and isolation explicitly scoped out; no pgwire.
- **EXO-547** (Done 2026-12-08) / **EXO-510**: consumer seam; ThoughtCtx
  **quarantined/deprecated by owner ruling** ("do NOT use ThoughtCtx"); virtual
  tuple bag = state reference, method = transformation, virtual view =
  continuation; no new intent IR/registry/state carrier.

## 6. Consequence for the D-DUR-2 census doc

`d2-quack-census.md` §"lance-graph-flow" and the orchestration rows in
`d2-capability-matrix-quack.md` are superseded by this document. The verdict
"native orchestration ❌ missing" becomes: **orchestration exists (graph-flow /
graph-flow-lance / z8run), but durable crash recovery, timers, retries and the
admitted→landed witness step are missing.** See
d2-correction-external-boundary.md for the boundary matrix and revised proposal.
