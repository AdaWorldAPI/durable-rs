# D2 architectural census — Quack stack (D-DUR-2 extension, EXO-551)

Substrate: AdaWorldAPI/lance-graph@cf1f1a6a23af4005ad9bc21122034a47af9244d9
(HEAD 2026-12-08; merge verified: PR #2160 base db8efbf IS an ancestor of HEAD).
Legend: OBSERVED (source-verified at this SHA) / INFERRED / UNVERIFIED.

## 1. lance-graph-quack @cf1f1a6 — OBSERVED

- "A columnar query surface whose operators are masking ops" (src/lib.rs
  header): DuckDB's operator vocabulary (scan/filter/project/aggregate/group)
  where every operator LOWERS to a mask-risc `Program`. Deliberately absent:
  expression interpreter, volcano iterator, per-operator kernel library,
  physical dyn-Operator chain, separate validity bitmap (NULL = the column's
  resident mask plane; `Filter::sql_where` gives SQL three-valued semantics),
  hash GROUP BY (groups are gated equalities).
- Hard rule (OBSERVED): "this crate may build a Program and must never
  evaluate one." Single evaluator = mask-risc. No second engine exists here.
- Two lowerings, one meaning (OBSERVED): `lower` (in-place, chaining, can
  skip) vs `lower_fused` (Ternlog fuser, fewer passes); one differential suite
  runs both against a per-row oracle.
- Cost model inside admissible plans (OBSERVED): the survivor skip rewrites
  `g ∧ rest(X₁..Xₙ)` so predicates run only in words where plane `g` has a
  survivor; soundness argument stated in the header (gating passes NOT/OR).
- `bind.rs` (OBSERVED): the Binder is the consumer's resolution membrane —
  names/literals bound ONCE to a fixed-width numeric `Query`; Quack is
  ID-agnostic after binding; canonical little-endian byte rules; "no text
  exists past this line".
- `set.rs` (OBSERVED): a contract `SetExpr` (DT64 guard, relalg selection) is
  translated — pure translation, nothing read, nothing evaluated — into a
  Quack `Filter` lowered like any other filter. **This is the existing
  predicate-lowerer for set-theoretic admission conditions.**

## 2. lance-graph-mask-risc + ndarray::simd @cf1f1a6 — OBSERVED

- Sole evaluator (`execute_into`, scratch owned by caller). quack builds,
  mask-risc runs; ndarray::simd supplies the masking algebra (mask_and,
  checked i64 arith that refuses overflow, gallop seeks, strided group sums).
- `graph_hop.rs` (OBSERVED): one-hop graph fold over BORROWED SoA edge lanes,
  but **QUARANTINED** (ISS-GATHER-HOP-1616, no-gather ruling 2026-10-16):
  compiles only under off-by-default `quarantined-gather-hop`. Green tests
  are explicitly "internally consistent, not allowed shape". A version-
  attested pre-fold BIND (D-RMAP-1A) is a separate, UNAPPROVED proposal.
  → Native graph traversal exists only in restricted/quarantined form;
  unrestricted traversal must come through approved binds, not this module.

## 3. DT64 BindStore / ClassMethods + Register contract #2160 — OBSERVED

- PR #2160 (merged 2026-11-23, +651/-63, 12 files) implements
  `register-contract-reconciliation.md` §0: a row is
  `identity[index].key : identity[index].value`, read at ONE ordinal; the join
  is the LAST step; nothing materialized except returned cells.
- **Law lanes** (`contract::lane_law`, `LaneBinding::bind_law`): a value lane
  that is a declared rule over a key lane; closed affine op set
  `x ↦ (mul·x+add) mod m`; stacks fold to ONE op (`then`/`compose`); refusals:
  non-composable moduli, out-of-modulus constants, out-of-modulus keys;
  placement = `apply` (executes), kept apart from metadata-only `algebra_law`.
  No new planner/opcode — a law is a lane property.
- **`borrow_all_at`** (dt64 lane.rs): runs the by-reference check once, uses
  the resolving frame as witness; positions refused as
  `LaneRefusal::Frame` before any lane is lent if the frame is not the
  source's current seal; allocates nothing. Family: `borrow_all`,
  `borrow_all_selected`, `borrow_all_present`, `borrow_all_present_bound`,
  `borrow_all_at`, `borrow_all_selected_present_bound` — in-place lending,
  field order preserved.
- ClassView / ClassMethods: late label resolution through the codebook view;
  `fields_at` / `lens_fields_at` read at bound revisions (PR #2160 keeps this).
- DT64 header contracts unchanged: immutability (BehaviourImmutable),
  idempotent register, versioned routing, named Refusals ("UNKNOWN is never
  empty").
- PR-reported test counts (OBSERVED-from-PR, not re-executed here): dt64 158
  pass; xlog 113 pass; pg-row/intake pass against PostgreSQL 16.15 with equal
  gate counts (select-all 276, where-k3 139, selection-bag 82, left-join 276).

## 4. XLOG / xlog::Cube @cf1f1a6 — OBSERVED

- Admitted chain-query layer; no write path (see obligation ledger §3).
- `Cube::materialize_rows` fixed by PR #2160: per-side row positions, right
  side grouped by join coordinate in one counting pass (pointer table over
  n+1 offsets), each left row meets exactly its bucket, keys decoded only at
  the edge via DR's tile view; output and order unchanged; oracle-checked
  over three W256 tiles (600 ids, four orientations, bag relation).
- Domain independence: cubes admit `q(Y) :- r(X,Y), s(Y,Z)` with plain
  `Bounds`/u32 pairs — no workflow semantics leak into the cube.

## 5. lance-graph-flow — OBSERVED ABSENT

- No such crate at HEAD. D-LFA plan (2026-10-21): "lance-graph-flow does not
  yet exist in lance-graph"; assimilation seam identified in
  AdaWorldAPI/rs-graph-llm (graph-flow Task/NextAction/Pause/Resume, lance-abi
  handles with source generation); runtime assimilation waits for a validated
  replay/semantics seam. Do not treat rs-graph-llm as imported.

## 6. Temporal fabric — PARTIAL

- Only the r0 temporal tick probes (12/12 pass, test-only): witnessed u64
  tick lanes, stale-witness refusal, exact i128 duration sums. Open gaps
  recorded upstream: unsorted arrival order, no u64 intake lane, O(n) witness
  validation, single-u64 witness cannot attest (owner, tick) order.

## 7. CausalEdge64 (crates/causal-edge) @cf1f1a6 — OBSERVED

- One atomic u64 per causal edge: SPO palette (8+8+8), NARS truth (f,c 8+8),
  Pearl hierarchy (3-bit mask: prior/association/intervention/counterfactual),
  orientation, inference type, plasticity, temporal index (12 MSBs — temporal
  ordering = native u64 sort). Inference substrate for native inference ops.

## 8. Planner dispatch seam — OBSERVED

- `lance-graph-planner` Strategy #12 `WorkflowDAG`: workflow orchestration as
  graph execution, `PlanCapability::WorkflowOrchestration`, affinity 0.9 when
  the plan has workflow features. This is the existing capability-dispatch
  vocabulary a compliance-aware dispatch can extend — through
  `PlanStrategy`/`PlanCapability`, not a parallel registry.

## 9. DuckDB — external only

- `lance-graph-quack` is the native substrate (deliberately NOT DuckDB);
  DuckDB appears only in parity/compat harnesses (duckdb-selvec-compat).
  It remains usable as an independent differential oracle (config A/C checks).
