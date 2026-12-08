# D2R — D-DUR-2 reconciliation (EXO-551)

This set amends PR #3 (base `1aa7bbb`). It is **documentation and audit only**. D3 is not approved. The set proposes no production code, no new scheduler, no queue store and no registry change.

| file | deliverable |
|---|---|
| `00-evidence-ledger.md` | Revision pins plus every fact the other files rely on, each with `repo@commit:path:line` and a grade |
| `01-census.md` | 1. Corrected cross-repository census, plus corrections to the earlier PR #3 docs |
| `02-capability-obligation-matrix.md` | 2. Capability × obligation matrix, pinned to revisions. 3. Existing-versus-missing execution boundary |
| `03-composition-proposal.md` | 4. Minimal composition proposal (§1–2 superseded by `06`). 6. Remaining durability gaps |
| `04-falsifiers.md` | 5. Independent falsifiers F21–F37 with paired negative controls. Results in `07` |
| `05-polyfill-durable-functions-crosswalk.md` | 7. Crosswalk from Method Polyfills to Durable Functions (§2 superseded by `06`) |
| `06-durability-through-immutability.md` | Reconciliation after the EXO-552 ruling: composition, trajectory, what can be re-derived, what needs evidence, Microsoft comparison by guarantee, delegation |
| `07-falsifier-run.md` | F21–F37 run against main: observed results, disable runs, the F28 caller census. Probes in `probes/d2r-gate/` |
| `08-composed-native-witness.md` | One composed native function, real SIGKILL at four sync points, fresh-process re-derivation against an independent oracle; gaps G1–G8 classified. Probe in `probes/d2r-restart/`, receipts in `receipts/d2r8/` |
| `09-semantic-closure.md` | Semantic closure for G1–G8: source-pinned capability audit, historical-resolution and execution-identity witnesses (A1–A3, B1, B3 with two real processes), effect classes, full obligation matrix, six-way durable composition, and a dependency-ordered D3 proposal (not executed). Receipts in `receipts/d2r9/` |
| `10-authority-closure.md` | Authority closure before D3. It covers admission identity (re-derivation inputs; historical admission vs current authorization), retention (residency vs resolvability, A4), commit authority under two-process races (C1–C10 through the writer, I1–I7 on Lance append idempotency) and intake identity. It ends with an updated D3 decision matrix and the unresolved obligations. Receipts in `receipts/d2r10/` |
| `11-transport-publication-convergence.md` | Shared EXO-555/EXO-552 transport ledger at `lance-graph@719c575f`: exact pre-/post-submit copies, descriptor history, native-address/lifetime limits, and the unchanged cycle-store publication boundary. Source audit only; no D3 implementation |
| `11-publication-and-landing.md` | Publication and landing before D3. It compares strict expected-version publication through `lance-table-runtime` with Lance 15's composite key assertions and merge-insert (P1–P7). It also covers the authoritative chain across maintenance and retention (H1, H2), skipped and abandoned route versions (Q4) and the admission inputs. The commit point is placed deterministically at the conditional manifest create (C0–C2), with the object-store guarantee that depends on it. Last, the XLOG glove and funnel are shown to be one address correspondence (R1–R4: a landed join commutes with the tuple oracle with zero map lookups). Receipts in `receipts/d2r11/` |
| `12-deferred-capture.md` | H2: a capture deferred past *v*+1 through the existing `MapLog`, `LanceCycleWriter` and `restore`. Three arms (eager, deferred, coalesced): the deferred frame restores silently but mislabels all 64 positions at exact *v*1, while the coalesced form publishes at the cycle its bytes reflect. Plus a retry through a real writer: the retained capture reconciles and a re-sampled one is refused (`HashConflict`). Receipts in `receipts/d2r12/` |

Grades: **OBSERVED** (read in source at the pinned revision), **INFERRED** (reasoning from observed rows, stated), **PROPOSED** (design, not built), **UNVERIFIED** (not read or not executed).

Out of scope: the R0/R1 upstream delta and R0 compatibility. Kimi owns that work in EXO-553. Nothing here claims R0 compatibility.

The earlier `docs/d2-*.md` files stay unchanged as the record. Where this set corrects them, `01-census.md` quotes the earlier line and cites the evidence that contradicts it.

## Which earlier statements are superseded

If an earlier doc and this set disagree, this set is canonical. The specific conflicts:

| earlier statement | status | replaced by |
|---|---|---|
| `d2-minimal-binding-proposal.md:17-20` builds a queue/lease/timer layer inside the adapter | **SUPERSEDED**. It conflicts with F20 (`d2-correction-falsifiers-gaps.md:46`) and with the operator constraint that D3 is not approved | `03-composition-proposal.md`: durable scheduling stays in the external engine; no native queue or lease store |
| `d2-compliance-pushdown.md:33` adds an `ExternalProviderOp` to the planner vocabulary, and F9 (`:88`) expects lowering to it | **WITHDRAWN as a proposal**. Duroxide is investigated through the existing contracts first. F9 stays as a research question, not a design target | `03-composition-proposal.md` §1, §3 |
| F14 (`d2-compliance-pushdown.md:93`), no second engine | **KEPT**. It now also covers the queue/lease/timer layer | F20, `03-composition-proposal.md` |
| `d2-correction-external-boundary.md:52-57`, Duroxide as one more `CapabilityExecutor` target behind the gate | **REVISED**. Recommended direction is reversed: a Duroxide activity calls into the existing gate (`dispatch_via`) with a fresh invocation on every attempt | `03-composition-proposal.md` §1 |
| `d2-correction-external-boundary.md:27-28`, `take_result()` is `None` iff the hard gate refused | **CORRECTED** | `01-census.md`; ledger A8, A9 |
| `d2-correction-external-boundary.md:82`, RBAC is checked at execution time | **CORRECTED**: false when a `Committed` invocation is re-dispatched, and RBAC is skipped when `required_role` is `None` | `01-census.md`; ledger A2, A3, A6 |
| `d2-correction-external-boundary.md:105`, session persistence EXISTS | **QUALIFIED**: the session is a last-writer-wins snapshot, and the z8run node saves only at `WaitingForInput` | `01-census.md`; ledger B2, B3, B8 |
| `03-composition-proposal.md` §1–2: Duroxide activity as the unit of execution (Duroxide calling into the gate) | **SUPERSEDED by `06`** (ruling in EXO-552, 2026-12-08: durability through immutability). Duroxide is a reference and a possible provider of effect execution, not the architecture. §3–§5 (compliance separation, G1–G19, next gate) stand |  `06` §0, §6 |
| `05-polyfill-durable-functions-crosswalk.md` §2: is a DT64 method an orchestration or an activity | **SUPERSEDED by `06`**: a Method Polyfill is immutable behaviour, never a Durable Function, workflow or activity. The §1 concept table stands as a comparison of observable guarantees | `06` §2, §5 |

The split between the two kinds of work:
- **Native-provider research** asks what lance-graph and rs-graph-llm already guarantee. That is this set's matrix (`02`).
- **External-executor experiment** means running Duroxide as the durable engine around the existing gate. That is `03` and the falsifiers in `04`.

Neither is approved for implementation.
