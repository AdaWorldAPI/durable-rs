# D2 Correction — Existing External Execution Boundary & Revised Minimal Binding Proposal

**Status:** chain OBSERVED at rs-graph-llm@148ec77; proposal PROPOSED.
Supersedes the `ExternalProviderOp` sketch in `d2-compliance-pushdown.md`.

## 1. The boundary already exists (OBSERVED)

`graph-flow-action-ogar/src/lib.rs` implements exactly the seam the D-DUR-2
proposal sketched from scratch:

```
ActionInvocation            (lance_graph_contract::action — the carrier)
      │ commit_via          (cold floor: def-match → RBAC → state guard → MUL)
      ▼
ActionState::Committed      (gate outcome; sticky terminal, not re-adjudicated)
      │ dispatch_via        (graph-flow-action: routing → cold floor → hot path)
      ▼
GatedOgarHandler::handle    (hot path — reached ONLY post-commit)
      │ executor.execute(capability, bound_params)
      ▼
CapabilityExecutor          (OGAR ogar-from-schema)
      ├─ NativeCommandExecutor   (native target — exists, tested)
      ├─ REST executor           (arago HTTP-callout shape — exists, feature "rest")
      └─ Duroxide                (*** candidate additional target — NOT built ***)
```

Structural proof the gate is real (OBSERVED): `take_result()` returns `None`
iff the hard gate refused — the executor never ran; tests assert this. Handler
outcomes are typed per deciding layer: `Denied` (def/RBAC), `Postponed`
(MUL Hold), `Escalated` (MUL Block / guard veto / post-commit executor
failure), `NotApplicable` (routing). Post-commit executor failure is
**escalated, not silently dropped**.

Dependency hygiene (OBSERVED): `graph-flow-action` depends on
`lance-graph-contract` only (`I-ACTIONHANDLER-IS-KGV-NOT-CHOKEPOINT`);
the OGAR coupling lives solely in `graph-flow-action-ogar`. The two sides meet
only at that crate's API — no second contract copy.

Behaviour addressing for remote targets already has a decision (EXO-254,
DECISION): anything needing a delegate defines its target through the left side
(`domain:appid`); no left side = localhost. External execution is an **address**
question on an admitted method, not a new engine.

## 2. Correction to the D-DUR-2 proposal

`d2-compliance-pushdown.md` proposed a new `ExternalProviderOp` boundary node
under `PlanCapability`. **Revised: do not introduce a parallel execution
authority.** The existing chain (ActionInvocation → commit_via →
ActionHandler → CapabilityExecutor) is the external execution boundary; it
already has RBAC, state guard, MUL, typed refusal outcomes, a REST target and a
testable gate. Duroxide (or any Microsoft-stack provider) should be
investigated as **one more CapabilityExecutor target behind the existing gate**,
not as a second dispatch tree.

Concretely (PROPOSED, D3 scope):

1. **DuroxideTarget: impl CapabilityExecutor** (in a new seam crate, e.g.
   `graph-flow-action-duroxide`, mirroring `graph-flow-action-ogar`'s shape:
   contract-free coupling isolated in one crate). Each gated action maps to a
   durable activity; the orchestration envelope stays graph-flow.
2. **Placement admissibility is checked BEFORE the gate**, as a plan-level hard
   predicate (see §3): a non-admissible placement never reaches `commit_via` —
   it is refused at plan time; an unauthorized provider is never invoked to
   "return empty".
3. **Witness:** the existing gap EXO-506 (admitted ≠ effect-ran ≠ landed)
   must be closed first or in the same D3 slice: a `Landed` state / landed
   version tie (idempotency key → version) is the native piece the durable
   boundary needs for its at-least-once + idempotent re-drive contract.
4. **No new registry, scheduler or queue store.** Duroxide brings queues/leases/
   timers; until the D2-review gaps are closed, those are used as-is behind the
   gate, not reimplemented natively.

## 3. Compliance semantics — separation (per review correction)

The D-DUR-2 doc conflated several distinct checks. Correct layering (PROPOSED
as the reference model; each layer already has an owner contract):

| Layer | Question | Existing mechanism | Owner |
|---|---|---|---|
| Relational data predicates | which rows satisfy a condition | Quack `Filter`, `sql_where` three-valued, lowered + executed by mask-risc | quack/mask-risc |
| Method applicability | may this method apply here at all | `ActionHandler::capability` ∧ `applicability` (routing) + ON×WHEN×DO binding | graph-flow-action / dt64 |
| IAM authorization | is THIS actor allowed NOW | `commit_via` RBAC (`ClassRbac`) — **checked at execution time**; per EXO-206, scope equality is NOT IAM; no read path calls IAM today (UNVERIFIED at HEAD) | ogar-auth / Zitadel (external) |
| Provider placement admissibility | may this operation run on THAT provider | **missing** — to be expressed as plan-level hard predicates over `PlanCapability` + EXO-254 left-side addressing; admissible plans only, cost optimization within them | D3 target |
| Data transfer authorization | may data cross THIS boundary | **missing** — pairs with the pg-row materialization terminal (`PgRows` = only materialization) | D3 target |
| Execution & completion evidence | did it run, where, with what result | **partial/missing** — gate outcome + post-commit result captured in-handler; no landed-version witness (EXO-506) | D3 target |

**Survivor skip is demoted** to what it is: an optimization within one data
population on an already-admissible plan. It is not, and never was, evidence
that an operation may run on a given provider. A forbidden execution path must
refuse explicitly (`Denied`/`Escalated`/named `Refusal`), never produce an
empty result set.

## 4. Existing-vs-missing execution boundary matrix

| Capability | State | Evidence |
|---|---|---|
| Action carrier with typed lifecycle | EXISTS | `ActionInvocation`, `ActionState` sticky terminal (action.rs) |
| Cold floor (def-match → RBAC → guard → MUL) | EXISTS | `commit_via`, `dispatch_via` + tests |
| Executor plug (kgV) | EXISTS | `ActionHandler`, `I-ACTIONHANDLER-IS-KGV-NOT-CHOKEPOINT` |
| Gated native executor | EXISTS | `GatedOgarHandler` + `NativeCommandExecutor` |
| Gated REST executor | EXISTS | `rest.rs` behind same gate |
| Executor-failure escalation | EXISTS | `HandlerOutcome::Escalated` on post-commit failure |
| Remote target addressing | EXISTS (decision) | EXO-254 left side `domain:appid` |
| Orchestration envelope (graphs, sessions, pause/resume, fan-out/in, HITL) | EXISTS | graph-flow / graph-flow-lance / z8run (see cross-repo census) |
| Session persistence | EXISTS (postgres/in-mem/surreal) | `storage_postgres.rs` — but context JSONB; no durability semantics |
| **Landed witness (admitted ≠ ran ≠ landed)** | **MISSING** | EXO-494 S4, EXO-506 O4 |
| **Idempotency → landed version** | **MISSING** | EXO-506 falsifiers |
| **RBAC hole: `required_role: None` passes** | **MISSING (known hole)** | action.rs:343-358; ISS-SIX-DECISIONS-NOT-EXECUTED-ACTION-GATE |
| **Call-parameter channel** | **MISSING** | EXO-291 (17 ActionDefs refused) |
| **IAM check at read/execution time** | **MISSING** | EXO-206 ruling; no DT64/Quack read path calls IAM |
| **Provider placement admissibility predicates** | **MISSING** | D3 target (§3) |
| **Data transfer authorization at materialization boundary** | **MISSING** | D3 target (§3) |
| **Durable crash recovery (kill -9 mid-action, resume exactly)** | **MISSING** | no claim in rs-graph-llm; graph-flow-lance "not here" list |
| Durable queue / lease / timer | MISSING (native); available behind boundary via Duroxide | D2 capability matrix, unchanged |
| Cross-boundary provenance carrier | MISSING (partial: CE64/tick lanes exist) | unchanged from D-DUR-2 |
