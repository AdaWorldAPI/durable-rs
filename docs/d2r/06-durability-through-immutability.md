# D2R-6: Durability through immutability (supersedes D2R-3 §1–2 and D2R-5 §2)

**Status:** this is a documentation and audit reconciliation after the operator ruling in EXO-552 (2026-12-08): *durability through immutability*. D3 is not approved, and nothing here is built.

Grades: OBSERVED (read at the pin), INFERRED, PROPOSED, UNVERIFIED. The pins are `00-evidence-ledger.md` plus `RUFF` = AdaWorldAPI/ruff `bc9fa0ab`. LG, OG and the other keys are the same as in the ledger.

## 0. What was wrong in D2R-3 and D2R-5

- **D2R-3 §1b** made the Duroxide activity the unit of execution, wrapping `dispatch_via`. **D2R-5 §2** then asked whether a DT64 method "is an orchestration or an activity". Both start from Microsoft's programming model and try to fit DT64 into it.
- **Corrected premise.** A Method Polyfill is an immutable behaviour definition. It is not a Durable Function, a workflow instance or an activity.
- **Where functions sit.** Functions are compositions on top of those definitions, over versioned data.
- **Where durability sits.** It belongs to the composition and its continuation, never to the method contract. The method contract gets no workflow state, retry metadata, execution identity or lifecycle.
- **Duroxide's role.** It is an independent reference and a possible execution provider. It is not the architecture.
- **What survives from D2R-3.**
  - The effect-side findings and gaps G1–G19.
  - The digest-not-`MethodRef` rule.
  - The compliance-check separation.
  - Only the direction framing (§1) and the method-to-activity mapping (D2R-5 §2) are superseded.

## 1. The layers, as built

| layer | property | where, at the pin | grade |
|---|---|---|---|
| Method Polyfill | immutable behaviour per classid; override = derived classid + re-route | DT64 `BindStore::register` refuses any other binding (`BehaviourImmutable`), `LG:lance-graph-dt64/src/lib.rs:32-40, 833-876` (C3) | OBSERVED |
| Method version | `binding_digest`, FNV-1a 128 over the whole binding, deterministic across processes | `lib.rs:418-477` (C5) | OBSERVED |
| DR | versioned, append-only address fabric; never compacts (EXO-256); "the mapping is versioned, the contents are not" (EXO-255) | `LG:lance-graph-dt64/src/dr.rs:862-881`; `.claude/knowledge/bindstore-raft-tikv-dr-addressing.md` §4 | OBSERVED |
| DR, physical | each advance = one cycle = one Lance version via `LanceCycleWriter`. `advance_at` is applied only after the seal ticket is `Ok`; a failed seal leaves a gap. `restore` replays every sealed cycle; bound lane values ride in the same advance | `LG:lance-graph-dt64-lance/src/lib.rs:1-55`; tests `tests/map_log.rs:175, 282, 395, 421, 442, 540` (not run here) | OBSERVED (code); tests UNVERIFIED |
| CodeGraph / Ruff | static composition map of a source application. Call and structure rows, order lane, receipt with source digest, witnessed effects | §2 | OBSERVED |
| Function composition (native) | `ogar-loco` function bodies, R2IL plans, VRL recipes, graph-flow graphs | §2 | OBSERVED |
| Function execution | re-derivation against a version basis | §3 | OBSERVED for VRL and R2IL; INFERRED as a general rule |
| Thought git (resident branches over W0) | W0 = persisted state, W1..=63 resident thoughts; only an admitted change lands, through the one canonical writer `LanceCycleWriter`. **"There is no receipt. Replay is class-governed"**: input = a sealed Lance version, computation = an admitted immutable DT64 method (`MethodRef`: class, method, sig rev, binding digest); "running the same admitted method against the same sealed version is the replay. Nothing beyond the landed sparse cycle is stored." The D-TGB-4 receipt was removed (EXO-379) | `LG:crates/lance-graph-thought-git/src/lib.rs:1-48` | OBSERVED |
| Effect classification | eight shared `EffectClass`es (OGAR, odoo-rs, zammad-rs, HIRO). Queries and derived values may be DT64 methods with F000 fold effects; everything else is never F000 and goes to `commit_via` as an `ActionInvocation` | `OG:crates/ogar-vocab/src/effect_class.rs:1-110`; `OG:docs/SHARED-DO-DESIGN.md:16-27` | OBSERVED |
| New intake | new information, landed as a DR advance | dt64-lance `MapLog::advance(_lanes)` | OBSERVED |
| External effects | need independent completion evidence | §4 | gap, see G2 |

## 2. How functions are composed from immutable methods (Question 1)

**Effect classification is an existing contract, not a proposal.** `ogar_vocab::effect_class` holds eight classes, identical in OGAR, odoo-rs, zammad-rs and HIRO:
- `FrameworkGenerated`, `PurePredicateCondition`, `FieldTransform`, `Validation`;
- `LifecycleWrite`, `TransactionEffect`, `ExternalHost`, `Unresolved`.

The rule, quoted there from zammad-rs: "An F000 word is a fold over a population. It never authorizes a write, an ordered lifecycle step, or a commit-stage effect" (`effect_class.rs:1-24`).
- A Method Polyfill (lens `0xFFFF::0xF000`, 17 words) is therefore pure *as a fold* by construction.
- Every effectful behaviour is classified and handed to the gate as an `ActionInvocation`, never registered as an F000 effect (`SHARED-DO-DESIGN.md:16-27`).
- `ActionDef` stays as the upper declaration layer: identity, defaults, causal precondition, effect facts. The method is what it registers as (§9, ruling 2026-11-19). Retry and recall belong to the actor layer above `ActionDef`, never to the method.

Four composition surfaces exist. None of them adds anything to the method contract.

1. **`ogar-loco` function bodies.**
   - One function is one 512-byte node of `(function : value)` calls into a 256-entry codebook. A user function is another index in the same codebook. "There is no opcode distinct from a function call." (`OG:crates/ogar-loco/src/lib.rs:1-60`)
   - Frontends lower into it: Blockly, elixir-shaped templates, and **PowerShell-shaped pipelines**. In `ogar-flow-m365`, `Get-MgUser … | Select-Object … | Export-Report` compiles to one loco body (`OG:crates/ogar-flow-m365/src/lib.rs:1-35`).
   - **Effect classification is on the operation, not the method.** `Effect { Read, Export, Mutation, Execution }` and a `Capability` sit on each `Operation`. `Mutation` and `Execution` are "never executable in this crate" (`adjacency.rs:32-43, 123-137`). OBSERVED.
2. **R2IL plans over a DT64 method.**
   - `Prepared` carries `plan_id`, an FNV-1a over the method ref including its binding digest, lens and steps (`LG:lance-graph-r2il/src/binding.rs:180-193`, C11).
   - The DO folds run under an `ExecPermit` in mailbox-lanes `act` (C8, C10). OBSERVED.
3. **VRL recipes** (`LG:lance-graph-vrl/src/lib.rs:1-70`).
   - "The stored answer is a recipe, never rows."
   - Every terminal reads through one `LaneBinding::borrow_all`. "A recipe run after the source's frame moved is refused there, never read against new lanes."
   - The fold is one mask-risc `Program`. OBSERVED.
4. **graph-flow graphs** (rs-graph-llm): tasks and edges, with a snapshot session (B2–B9). This is the only surface that persists mutable execution state, and it is the weakest (G6–G9).

**CodeGraph and Ruff are the map of the source application's composition, not a runtime.**
- `ruff_codegraph` projects a Rails `app/models` harvest (`ruff_ruby_spo`) into rows, an order lane and a receipt (`RUFF:crates/ruff_codegraph/README.md`).
  - Rows are `DEFINES`, `CALLBACK`, `CALLS_NAMED`, `UNRESOLVED_CALL`, and `READS`/`WRITES`/`GUARDED_WRITE`/`RAISES`. The last four are graded POSSIBLE (derived from names).
  - The order lane keeps callback and body order.
  - The receipt carries the source snapshot digest and a conservation account. A projection that does not balance writes nothing.
  - Only the `ruby-rails` frontend is wired. Zammad and OpenProject are Rails applications, so they fall in this lane (INFERRED). Running them through it was not checked here.
- The Rust side is `ruff_charon` → `lance-graph-codegraph`:
  - call rows, graded confirmed / possible / unknown (`query.rs:1-15`);
  - **witnessed effects**, `Assert(tag)` and `DerefWrite{Arg,Local}` (`effects.rs:1-38`).
  - "A function with no row is **not** proven free of that effect" (`effects.rs:8-15`).
  - Effects reached through calls come with explicit `ReachLimit`s (`effects.rs:323-371`).
  - Certificates and Verus proofs attach to a crate revision and are refused on other source (`certificate_store.rs:1-15`).
- **Coverage across the named sources:**
  - **ERP/odoo:** `ruff_python_spo` has `odoo_nav`, `odoo_quad`, `odoo_regions` and `odoo_views` modules (file names OBSERVED). No CodeGraph projection exists for Python (README "What it does not do").
  - **VRL:** `lance-graph-vrl` above.
  - **PowerShell:** `ogar-flow-m365` above.
  - **Java:** no frontend was found in `ruff/crates`, `OGAR/crates` or `lance-graph/crates`. Grade UNVERIFIED, not absent; a `lance-graph-java` sibling is mentioned in workspace docs but is not in this session.

## 3. How the execution trajectory is represented, and what can be re-derived (Questions 2 and 3)

**The native representation of a trajectory is a reference, not a history.** This is already the stated design of thought git (`lance-graph-thought-git/src/lib.rs:34-41`): input = sealed Lance version, computation = admitted `MethodRef` with its binding digest, and the replay = running it again. It generalises to the owner's replay key plus the composition (corrected 2026-12-08 after review in EXO-552: an earlier version collapsed the data version into the route version). The owner's replay key is *data version × DR reference × BindStore version*, and the three move independently (`LG:.claude/knowledge/register-contract-reconciliation.md:118-139`):

- **data version:** the source's sealed generation, `FrameRevisions::source` (for Lance, the dataset version the lanes come from);
- **DR reference:** `FrameRevisions::{relation_map, coordinates}` plus `RouteVersion`, under which mappings are kept;
- **BindStore version:** the registered class reference (classid, revision, basis digest), i.e. the DT64 `binding_digest`;
- plus the **composition id:** loco function identity, R2IL `plan_id`, or VRL recipe.

An artifact is reused only while every component it depends on is unchanged; otherwise it is recomputed or replayed under the old key. Replaying a mapping reproduces the assignment, not the values: contents stay with their source owner (EXO-255). A refusal under an old key means "not witnessed for this version", not "refuted" (EXO-256).

What the key does not yet carry, per #2327's own audit (`docs/research/d-cogflow0-register-contract-audit-v1.md`, Kimi's note in EXO-552): U1 operand ↔ composed-view correspondence, U2 guard executed over the population, U3 a persisted replay triple. All three are UNBOUND, so a re-derived method realization is not yet proven.

R2IL already returns a `Receipt { plan_id, method, frame: FrameRevisions, steps_executed, programs_run, output }`. It is bounded and "not a proof" (C11). Given the same tuple, a deterministic read or fold composition is re-derived, not replayed from a stored history. That is the claim. Its limits, OBSERVED at the pin:

| re-derivable from versioned references | condition | grade |
|---|---|---|
| the method behaviour | the digest still matches; behaviour is immutable per classid (C3, C5) | OBSERVED |
| DR mappings at any past version, after restart | `restore` replays every sealed cycle exactly (`dt64-lance/src/lib.rs:32-35`) | OBSERVED (code) |
| bound lane values at the **latest** version after restart | `Restored.lanes` is "as of the last cycle that wrote it" (`dt64-lance/src/lib.rs:705-716`) | OBSERVED |
| bound lane values at a **past** version after restart | each cycle is its own Lance version, but no reader at the pin returns lane values at a past version | INFERRED retained physically; **not readable today** |
| a re-run under admitted reads at a past version after restart | frames do not survive a restore; issuing frames at a past version after a restore is "a DR owner decision this crate does not make (OPEN)" (`dt64-lance/src/lib.rs:51-55`) | **OPEN** |
| kept DR × DT mappings (`MapTable::keep / kept_under`, #2150) after restart | the kept log is the in-memory field `MapTable.kept: Vec<Kept>` (`dt64/src/dr.rs:880`); `dt64-lance` restores the map log, not the kept log | OBSERVED in memory; **not restored today** |
| content outside DR-landed lanes | stays with its owner (Lance dataset versions, EXO-255) | owner-specific, UNVERIFIED per source |

**Not re-derivable, so it must be landed or evidenced:**
- New intake: the DR advance itself.
- External observations, such as `ogar-flow-m365`'s `DirectoryObservations` from Microsoft Graph. They are re-derivable only once landed as intake.
- Wall-clock time and randomness.
- The authorization decision as it was at time T. IAM is boundary 5 and is never inferred from DR scope (`dr-dt64-locality-execution-contract.md:97-103`). It is either re-checked or carried as evidence.
- The completion of an irreversible external effect.

## 4. Which externally observable transitions need durable evidence (Question 4)

There are exactly four, and each is new information. **PROPOSED:** each is landed as intake through the existing DR advance, with no second ledger.

1. **Intake accepted.** An input enters the system. That is a DR advance, with a seal ticket before `advance_at` (OBSERVED pattern). Acknowledgment comes after the seal: the owner settles a ticket and does not wait.
   - Contrast: the action-ws daemon persists nothing before its ack, and sends the ack with the result, so its ack is not acceptance (A11). That is the pattern to retire, not the one to copy.
2. **Effect issued.** An irreversible `Mutation`- or `Execution`-class operation is dispatched to an external target.
3. **Effect completed or refused by the external target.** This is an external observation, landed as intake. It is the landed-version witness that EXO-506 and EXO-494 ask for (G2).
4. **Authorization granted at T**, when an effect must not be re-adjudicated on a later re-derivation (Q2 of the prior handoff).

Everything else in a trajectory (intermediate populations, fold results, routing) is recomputed, not persisted. That follows the DR × DT64 contract: "re-derive or materialize only when an explicit semantic, version or hardware requirement makes it necessary."

The owner's ruling already states the rule for effects (`SHARED-DO-DESIGN.md` §10, caveat 2): "An external effect cannot be un-landed … an `ExternalHost` or `LifecycleWrite` effect fires only after its thought commits, and its result lands as a later thought." Also from §10: a duplicate delivery lands the same thought twice and leaves the version unchanged; a recall is a thought that does not land; an undo is a compensating thought. **None of this is built:** landing, `checkout`/`log`/`diff`/`blame` and the driver API are listed as not built there (caveat 1, as of 2026-11-19). Since then, `lance-graph-thought-git` has `ThoughtTables::land` (feature `land`) → `LanceCycleWriter` (`lib.rs:42-48`); its tests were not run here.

**The continuation of a function** = the composition reference plus the set of effect-completion facts already landed. On resume, the function is re-derived to its next effect boundary, and an effect with a landed completion is not issued again. PROPOSED. It needs idempotency at the target, or the completion fact landed before any retry; today neither exists (A4, A10, G2).

## 5. How native compositions meet Durable Functions semantics (Question 5)

The comparison is by observable guarantee, not mechanism. DTFx statements are from E5.

| Durable Functions guarantee | Microsoft mechanism | native counterpart | status |
|---|---|---|---|
| orchestration survives a restart and continues | persist every decision as a history event, replay deterministic code (E5) | both sides replay deterministic code. We re-derive the composition under its replay key (data version × DR reference × BindStore version, §3) instead of reading recorded activity results, and skip effects with landed completion | **PARTIAL**: past-version lane reads and frames after restore are OPEN (§3) |
| activity results are not recomputed on replay | history stores results | read/fold results are recomputed deterministically, and no store is needed. Only effect results need landing (§4) | **re-derivable for reads; MISSING for effects** (G2) |
| at-least-once activities + idempotency advice | retries + user idempotency | same obligation: target idempotency or landed completion before retry | **MISSING** (A4, A10) |
| durable timer | timer event in history | a timer fired is an observation of time: intake | **MISSING** (no native timer; B4) |
| external event / wait | event in history, correlated by name | event payload landed as intake; correlation by composition reference + wait name | **MISSING**: today's resume has no wait correlation (B9) |
| sub-orchestration | child history | a composition calling a composition (loco functions are codebook indices) | **PARTIAL**: loco composes; durable continuation is the same OPEN as row 1 |
| versioning | deterministic-code constraints + versioned registration | immutable behaviour + digest + derived classid on change (C3, C5) | **stronger by construction** for method behaviour (INFERRED); composition versioning UNVERIFIED |
| crash-consistent acknowledgment | engine acks after history append | seal ticket before `advance_at` (dt64-lance) | **OBSERVED pattern; crash-kill not tested** (UNVERIFIED) |

**Corrected 2026-12-08 (review in EXO-552).** An earlier version said Microsoft must persist orchestration local state and the current step, which we would reconstruct. That was too generous to our side. Microsoft also reconstructs both by re-executing the deterministic orchestration code (E5: replay). What it reads back from history instead of re-running are the **activity** inputs and results. Per the review, it can also store references instead of large payloads; that is UNVERIFIED here because the Microsoft Learn pages were blocked by the proxy (Q5).

So the difference is not replay against no replay. It is where activity boundaries sit and what crosses them:

| Durable Functions | native approach |
|---|---|
| recorded activity inputs and outputs | version-addressable source data (the replay key, §3) |
| activity completion history | re-derivation where it is sufficient |
| serialized activity boundaries | resident method composition, no boundary between deterministic steps |
| orchestration replay | replay over immutable methods and DR references |
| external effect evidence | external effect evidence (§4) |
| explicit scheduling infrastructure | only where execution semantics demand it |

**The thesis to benchmark:** eliminating unnecessary activity boundaries, serialization and duplicated intermediate results between deterministic steps. Not the elimination of replay. PROPOSED, unmeasured.

**What both must persist:**
- inputs and external observations (our intake);
- effect completion;
- timers;
- the authorization decision if it is not re-checked.

## 6. Where Microsoft execution can be delegated under compliance (Question 6)

- **The candidate unit is an operation, not a method.** An effectful `Operation` (`Effect::Mutation`/`Execution`, `ogar-flow-m365` adjacency) or an `ActionDef` effect can be delegated to a Microsoft-hosted executor (Azure Durable Functions, Graph) or to Duroxide as a provider. Its completion returns as intake (§4.3). PROPOSED.
- **Read operations against Microsoft Graph** (`Effect::Read`) produce observations. Delegating them is a placement question, and their output is intake.
- **Compliance checks stay separate:** data predicate, method applicability, IAM at the boundary, provider placement, data transfer. **Placement and transfer have no refusal type today** (D2R-3 §3, F37). A forbidden delegation must refuse explicitly before dispatch.
- **Never delegated:** the method contract, the DR version basis, or the composition's re-derivation. Microsoft history is a reference for comparison, not our durability record.

## 7. What logical immutability does not prove

These need independent validation, and none was run:

| claim | needs |
|---|---|
| retention: past Lance versions are never removed | `SHARED-DO-DESIGN.md` §10 conflict 7: "Replay needs the base version still present; Lance cleanup removes untagged old versions." A retention or tag rule for every version a replay may name; not checked (UNVERIFIED) |
| recovery after process kill | kill-injection between `try_submit` and seal, and between seal and `advance_at`. The existing tests simulate a failed or ambiguous seal, not a kill (`tests/map_log.rs:282, 540`) |
| effect deduplication | F21, F24, F30 (D2R-4); no dedup point exists (A17) |
| atomic acknowledgment | ack after seal on every intake path; the action-ws daemon sends its ack with the result after synchronous dispatch and persists nothing first, so its ack is not durable acceptance (A11, F25) |
| past-version re-derivation after restart | a reader for lane values at a past route version, plus a frame-issuing decision (OPEN, dt64-lance:51-55) |

**Constraints kept:** no second version ledger (effect evidence lands as DR intake); no duplicate population store (results are recomputed); no competing method registry (DT64 `BindStore` only).
