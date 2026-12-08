# D2 compliance predicate pushdown — composition proposal + falsifiers

D-DUR-2 extension, EXO-551. No production implementation before D3 approval.
Substrate lance-graph@cf1f1a6; R1 contract duroxide 0.2.1; R0 UNVERIFIED.

## 1. The core observation (OBSERVED)

Execution admissibility is ALREADY expressible in native contracts:

- A DT64 `Guard` IS a contract `SetExpr` (dt64 header: "a SetExpr under a
  declared Logic: the same description Quack's WHERE evaluates").
- quack `set.rs` lowers any `SetExpr` to a `Filter` — pure translation.
- `lane_law` (PR #2160) derives a value lane from a key lane by a declared
  affine rule with typed refusals — i.e. a compliance attribute can be a
  LAW, not a column.
- The survivor skip gives the cost model: predicates under an admissibility
  plane `g` are evaluated only where `g` survives — "optimize within the
  admissible plans" is the existing rewrite, not a new optimizer.
- Typed refusal is the native error philosophy: UNKNOWN is never empty;
  LaneRefusal::Frame, LawSourceUnbound, BehaviourImmutable, etc.

So compliance pushdown does not need a policy engine. It needs ONE new plan
element and two carriers, all bound through existing mechanisms.

## 2. Minimal composition proposal (all PROPOSED)

1. **Admissibility plane per operation.** For each planned operation, its
   compliance predicates (data residency, policy class, required provider)
   are composed into the plane `g` under which the operation's predicates
   lower — via the existing SetExpr→Filter path. Inadmissible rows never
   reach the operator; nothing falls back anywhere.
2. **Boundary node, not boundary engine.** A single plan node type
   `ExternalProviderOp` in the existing planner vocabulary (extending
   `PlanCapability`, like WorkflowDAG does): marks an operation whose
   admissibility plane requires Microsoft/PG durable execution. It
   materializes ONLY its declared input cells (register contract §0: join
   last, returned cells only), carries a transition witness (source frame +
   tick witness), and hands off. No second binder, no second evaluator: the
   node is a lowering target exactly like any mask-risc Program.
3. **Transition witness.** Cross-domain rows carry (source sealed-version
   frame, tick witness, target execution id, provider tag). Native side:
   dt64 `borrow_all_at`-style frame witness + r0 tick witness. External
   side: duroxide execution id + a completion record. The witness makes
   provider provenance traceable per row, not per workflow.
4. **Recovery contract (explicit, no distributed atomicity).** Boundary
   handoff is at-least-once with idempotent disposition: a transition is
   certified by the external provider's own ack (duroxide ack obligation O2)
   plus a native re-drive record; after crash, the native side replays the
   witness log and re-drives uncertified transitions. Exactly-once external
   side effects are NOT claimed (TLA MAIN result; brief §differential).
5. **Planned-operation routing.** Regulated placement is decided per
   operation during planning (WorkflowDAG + capability flags), never per
   workflow. A plan containing a native-relation op, a CausalEdge64
   inference op, a graph op (through approved binds only) and a regulated
   df.* op is one plan with four domains, each witnessed at its boundary.

## 3. Differential proof plan (A / B / C)

- **A — Microsoft reference:** pg_durable/duroxide-pg execution of the same
  logical workflow. Lane A still BLOCKED (D0/D1); A-side fixtures are the
  e2e SQL corpus + duroxide e2e_samples. Oracle: DuckDB may serve as an
  independent differential oracle for the relational fragments.
- **B — native:** quack/mask-risc/xlog execution of the admissible fragment.
- **C — mixed:** policy requires at least one Microsoft/PG durable op; proof
  obligations per the brief:
  - Correct placement: admissibility planes evaluated at plan time; the
    regulated op's plane is satisfiable ONLY at the boundary node (F9).
  - No unauthorized native execution: any native path whose plane requires
    an external provider must refuse with a typed Refusal (F10).
  - Authorized transfer: only declared cells cross, under transition
    witness; multiplicity and NULL semantics preserved by the join-last,
    validity-plane contracts (F11).
  - Identity/multiplicity/workflow semantics: bag relations stay bags
    (xlog materialize_rows oracle is bag-checked); CausalEdge64 identity =
    one u64.
  - Recovery across transitions: crash at each boundary phase, re-drive,
    compare externally observable results (F12).
  - Equivalence: claimed only for the relational fragments where DuckDB
    differential and the per-row oracle already agree; elsewhere results
    are reported as witnessed, not "equivalent".
  - Provenance: every returned row's domain chain is reconstructible from
    witnesses (F13).

## 4. Falsifiers F9–F14 (extend d2-falsifiers.md)

| # | Hypothesis | Falsifying experiment | Pass criterion |
|---|---|---|---|
| F9 | Regulated ops are placed correctly | Plan a workflow whose policy forces op X external, with a native-only alternative; inspect lowered plan | X lowers ONLY to ExternalProviderOp; admissible native ops stay native |
| F10 | No silent fallback | Forcibly mark a native-executable op as requiring external provider, run | Typed Refusal (named variant), no execution, no fallback |
| F11 | Boundary transfer preserves semantics | Bag relation + NULL-bearing columns cross the boundary; compare counts and presence planes | Multiplicity exact; NULLs identical; join-last order preserved |
| F12 | Recovery across transitions | kill -9 at each boundary phase (before handoff, after handoff before ack, after ack) | Re-drive certifies exactly the uncertified transitions; no duplicate external effect (idempotency contract holds) |
| F13 | Provenance traceable | Sample returned rows; reconstruct domain chain from witnesses | Every row resolves to a witnessed chain; unresolved row = falsifier |
| F14 | No second engine | grep the composition diff for a new evaluator/binder/registry | Only PlanCapability extension + node lowering; quack still builds, mask-risc still evaluates |

## 5. Invariant compliance check (OBSERVED against census)

- Register #2160 / borrow_all: respected — no new register; binding through
  LaneBinding/PlanCapability only. Canonical ordinals/borrowed lanes:
  untouched. Bag multiplicity/NULL: enforced by contracts F11 checks.
- xlog::Cube domain-independent: boundary node does not extend Cube.
- No serialization in native hot path: boundary node is the only
  serialization point, and only for declared cells.
- No parallel registration/policy engines: admissibility reuses SetExpr
  guards + law lanes; refusal reuses named Refusal enums.
