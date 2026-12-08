# D2 minimal binding proposal — EXO-551

Scope: what a native binding would have to be, given the obligation ledger and
capability matrix. **No production implementation** — this is the D3 review
input. Upstream forks and reference implementations remain untouched.

## Proposal shape (all PROPOSED)

One new adapter crate (working name `durable-bind`), outside the three
reference forks, holding only thin wiring:

1. **Implement duroxide's `Provider` trait (R1) as a façade** over two native
   terminals:
   - durability/atomic-commit: supervisor cycle writer (single canonical
     writer; one sealed cycle per ack, mirroring TLA ack order H→outputs→Q→I);
   - fencing/replay: DT64 route versions + generation-qualified handles.
2. **Build the missing queue/lease/timer layer inside the adapter**, not in
   lance-graph: the capability matrix shows lance-graph has no queue, lease
   deadline, scheduler or session machinery, and the D-LFA plan forbids
   autonomous task commits. The lease table (token, deadline, generation) is a
   new thin store; renewal follows TLA FIXED semantics (advisory re-check,
   never-shorten, raise on zero-row).
3. **Use the conformance suite as the oracle from day one**: the crate's
   dev-dependency on `duroxide` (MIT, feature `provider-test`) and the
   thought-git oracle pattern (reference impl behind a feature gate) as the
   template. F1/F4/F6 run in CI before any performance claim.
4. **Resident projection as an optional read cache** (feature-gated): per-
   instance projections rebased like thought-git spaces; sealed history stays
   the source of truth; F4 guards equivalence.
5. **Clock model declared explicitly**: a MaxSkew bound is part of the public
   contract; beyond it the binding refuses renewal (F5), because the TLA model
   shows no variant survives unbounded skew.

## Explicit non-goals

- No changes to duroxide, duroxide-pg, pg_durable, or lance-graph.
- No SQL/`df.*` compatibility layer (lane A blocked; F8 pending).
- No exactly-once delivery claims (F6); side-effect idempotency stays the
  caller's contract.
- No benchmark comparisons before equivalent durability (per D-DUR-0 gates).

## Open items for D3 review

- Transaction boundary of supervisor WAL vs TLA ack statement order (F2
  needs the D4 crash witness either way).
- Whether lease storage rides in the supervisor cycle or a separate
  versioned store (affects F3's re-route semantics).
- R0 (0.1.30) trait delta vs R1 — fetch 0.1.30 source before any claim that
  the binding covers the integrated pg_durable set.
