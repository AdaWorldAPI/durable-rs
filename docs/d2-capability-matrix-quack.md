# D2 capability matrix extension — Quack, registers, predicate lowering, provider dispatch

Extends d2-native-capability-matrix.md (EXO-551 baseline). Same legend.
Substrate lance-graph@cf1f1a6; upstream R1 contract duroxide 0.2.1.

| Capability (D-DUR-2 need) | Native home | Status | Evidence |
|---|---|---|---|
| Relational execution (filter/agg/group, NULL semantics) | quack lower/lower_fused → mask-risc → ndarray::simd | ✅ exists, one evaluator, differential-tested | quack/src/lib.rs |
| Predicate admission as set algebra | contract SetExpr → quack set.rs → Filter | ✅ exists as pure lowering (DT64 guards already are SetExpr) | quack/src/set.rs |
| Predicate admission as affine law | lane_law / bind_law, folded op stack | ✅ exists (PR #2160), refusals typed | PR #2160 |
| Cost optimization WITHIN admissible set | survivor skip (under-gating below resident planes) | ✅ exists with stated soundness rule | quack/src/lib.rs |
| Register reads, join-last, no intermediate materialization | register contract §0 (PR #2160) | ✅ exists | PR #2160 |
| In-place lane lending with frame witness | dt64 borrow_all family + borrow_all_at | ✅ exists | dt64/src/lane.rs |
| Graph traversal | mask-risc graph_hop | 🟡 quarantined (no-gather ruling); approved path = version-attested pre-fold BIND (unapproved) | graph_hop.rs header |
| Native inference | causal-edge (CausalEdge64) | ✅ exists (atomic u64, Pearl levels, temporal MSBs) | causal-edge/src/lib.rs |
| Workflow orchestration as graph | planner WorkflowDAG strategy | 🟡 exists as planner strategy; no durable-execution semantics | planner/src/strategy/workflow_dag.rs |
| Operation-level provider dispatch (per-op, policy-gated) | PlanCapability vocabulary exists | 🟡 dispatch vocabulary exists; per-operation policy placement NOT found | planner traits; UNVERIFIED beyond strategy selection |
| Provider-boundary materialization node | "materialize only returned cells" is native; explicit boundary node NOT found | 🟡 principle exists, mechanism missing | PR #2160 §0; census §4 |
| Cross-domain witnessed transitions | dt64 frame witnesses + r0 tick witnesses | 🟡 witnesses exist per-domain; a joint transition witness NOT found | borrow_all_at; r0 probes |
| Execution-provider provenance carrier | — | ❌ none found | grep-based absence |
| Recovery/idempotency contract across provider boundaries | — | ❌ none found (must be explicit; no distributed atomicity assumed) | — |
| Durable queue/lease/timer (R1 Provider ops) | — | ❌ unchanged from base matrix: missing | base matrix |
| lance-graph-flow (LangGraph-ish surface) | — | ❌ does not exist (D-LFA, docs-first) | census §5 |

## Read

- Already exists and compliant with every architectural invariant in the
  brief: single evaluator, no second binder/register/engine, join-last, no
  intermediate materialization, typed refusals, domain-independent cubes,
  DT64 contracts preserved (PR #2160 is additive and ancestor-verified).
- Partially wired: admission predicates (SetExpr guards + law lanes) are
  lowered natively, but nothing yet PLACES a regulated operation at a
  provider boundary or refuses an unauthorized native path at plan time.
  The vocabulary to do it without parallel machinery exists
  (PlanCapability/PlanStrategy, named Refusal enums, witness frames).
- Genuinely missing: provider-boundary dispatch node, provenance carrier,
  cross-boundary recovery contract, and the whole durable queue/lease/timer
  side (unchanged from the base matrix).
