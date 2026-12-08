# D2-R10: Native authority closure before D3

Tracking: EXO-552. Related: EXO-553 (R0 baseline, Microsoft K3), EXO-554 (benchmark catalog).

This is a read-only audit with experimental witnesses. **D3 is not approved.** No production code, no coordination infrastructure and no reference fork changed. Sibling trees are clean (`receipts/d2r10/env.txt`).

## 0. Pins and receipts

| tree | revision |
|---|---|
| durable-rs | `2058eff` (main, D2-R9 merged) |
| lance-graph | `075602c` |
| OGAR | `e1e3734` |
| ndarray | `ff082e1` |
| Lance | `lance` 15.0.0, `lance-table` 15.0.0, `lance-table-runtime` 15.0.0, `object_store` 0.14.2, from crates.io |

All tests ran on the local filesystem object store.

Receipts in `receipts/d2r10/`:

| file | content |
|---|---|
| `run.log` | 36 passed: `authority` 10, `idempotent_append` 7, `restart` 19 |
| `disable-base.log` | candidate 1 with its base+1 half removed: C7, C8 and C10 red |
| `disable-first.log` | candidate 1 with its first-per-cycle half removed: all green (see §3.3) |
| `disable-idempotency.log` | candidate 2 without the idempotency property: I1, I2, I3, I5, I6 red |
| `lance-commit-audit.md` | the source map behind §3.1 |
| `admission-audit.md` | the source map behind §1 |
| `env.txt` | pins and toolchain |
| `Cargo.lock.resolved` | the probe's exact dependency resolution for these runs (lance 15.0.0, lance-table-runtime 15.0.0, arrow 59.3.3, datafusion 55.3.0, object_store 0.14.2). Stored as a receipt because the repo does not commit `Cargo.lock` |

The two audit maps were drafted by delegated reviewers. Every claim this document relies on was re-read at its cited line before use.

New probes:

- `probes/d2r-restart/tests/authority.rs`: candidate 1, through the existing `LanceCycleWriter`.
- `probes/d2r-restart/tests/idempotent_append.rs`: candidate 2, Lance's own primitive, driven directly.
- `restart.rs`: test A4 is added.

Every concurrent test uses separate OS processes, synchronised by a printed hold line and a line written to stdin. No sleep places a fault.

The race tests (C1, C3, C6, I1, I3) release both workers before collecting either, so the two commits are in flight together:

- The C tests hold each writer after open.
- The I tests hold each worker after its transaction is staged.

C1, C3, I1 and I3 repeat for 8 rounds each. The winner varies across rounds (C1: A won 6, B won 2; I1: A 3, B 5), so the commits do overlap. Overlap inside the commit handler itself is not forced; Lance's own `test_append_idempotency_concurrent` forces it in-process with a barrier handler.

Grades: **OBSERVED** (run, with a receipt), **IN SOURCE** (read at the cited line), **INFERRED**.

## 1. Admission identity

### 1.1 Authority map

All rows are IN SOURCE. Paths are relative to the repo named.

| input | owner | location | state |
|---|---|---|---|
| Group→role grants | OGAR `ogar-rbac` | `group_policy.rs:10-20` | **versioned**: "append-only log … `GroupRolePolicy::as_of` reads the state at any version". A revocation answers `Some([])`; "never named" answers `None` |
| Role templates | OGAR `ogar-rbac` | `role_template.rs:4-9` | versioned, same shape |
| Grant lookup at the gate | lance-graph `contract::action` | `action.rs:349-358`, inside `commit_via` | **live**: `rbac.actor_roles(actor_id)` and `grant_permits(..)`, with no version argument |
| Grant source | OGAR `ogar-rbac` | `lib.rs:83-89` (`GrantSource::roles_of`, `grants_of`) | **live**: no version parameter |
| Principal | lance-graph `ActionInvocation` | `action.rs:185-209` | **not recorded**: the actor is an argument, not a field |
| Method behaviour | lance-graph-dt64 | `lib.rs:32-40`; `MethodRef.stamp.binding()` at `:371-400` | **immutable per digest**: "behaviour never changes once registered … only routing is versioned" |
| Routing | lance-graph-dt64 | `RouteVersion`, `routed_at` | versioned |
| DT64 execution permission | lance-graph-r2il | `binding.rs:140-146` (`ExecPermit{methods}`) | caller-supplied: "a lab permission … who issues it is not decided" |
| Time of decision | lance-graph-planner | `temporal.rs:134-157` (`QueryReference`) | not an argument of `commit_via`, `run` or `act`. `hlc_tick` is deferred |
| Guard value, MUL verdict, `now_millis` | `commit_via` arguments | `action.rs:328-336` | caller-supplied, not recorded |

### 1.2 What a deterministic re-derivation would need

A past decision is reproducible iff every input is either immutable or read as of a recorded revision:

| element | status |
|---|---|
| Principal id bound to the invocation | ABSENT |
| Group→role `PolicyVersion` | EXISTS, versioned |
| Role→class grant revision | ABSENT (the gate's grant table is live) |
| Method digest; route version | EXISTS, immutable or versioned |
| Source revision behind the guard value | ABSENT (types exist; never captured) |
| Permit version | ABSENT |
| MUL verdict; decision time (HLC) | ABSENT |

**Verdict: historical admission is NOT re-derivable today** (IN SOURCE). It does not need persisting either, but the decision tuple is larger than three bindings. Three are **necessary** for any gate:

- the principal;
- the grant-table revision the gate read (group→role **and** role→class; the second is not versioned today);
- the guard's source revision.

They are **not sufficient** on their own. The complete tuple for `commit_via` also needs every other ABSENT row in the table above:

- the permit version, on the DT64 path;
- the MUL verdict, or the inputs and revision it was computed from;
- the decision time (HLC);
- the identity of the action or decision function, which the method digest gives on the DT64 path.

A gate that reads fewer inputs needs fewer bindings. Each binding is a revision or an identity, never a stored decision. This keeps the D2-R9 G5 ruling: prefer re-derivation over persistence. Current authorization before every effect (§1.3) is a separate requirement and does not depend on this tuple.

There is one prerequisite. The gate must read grants **as of a revision**. The versioned policy exists (`GroupRolePolicy::as_of`), but nothing implements `GrantSource` on top of it. This is a closed search over `impl.*GrantSource for` in both repos' `crates/`: the implementations that exist are fixtures.

### 1.3 Historical admission vs current authorization

- **`commit_via` re-checks nothing on a re-drive.** A sticky terminal state returns before RBAC runs (`action.rs:337-340`), and `dispatch_via` runs the handler on `Committed` (rs-graph-llm `graph-flow-action/src/lib.rs:329-330`).
  - F27 (`probes/d2r-gate/tests/gate.rs:175-185`) observed it: after revocation, a re-drive executes again.
  - Its control (`:187-195`) shows a fresh invocation by the revoked actor is denied.
  - **So a historically valid admission authorizes a new external effect after revocation.** This violates the required invariant.
- **The DT64 path checks the permit on every run** (`binding.rs:659-661`; `act.rs:575-603` re-runs `act` with today's context). But nothing issues or revokes a permit.

**Required separation:**

- *Historical admission* is a re-derived fact about the past, read as of the recorded revisions.
- *Current authorization* is evaluated at the latest grant revision before **every external effect**, including a re-drive.

These are two reads of the same versioned table at two revisions. No second authority is needed.

## 2. Historical resolution and retention

### 2.1 Physical residency vs historical resolvability

**A4 (OBSERVED)**, `a4_version_cleanup_and_compaction_do_not_change_a_bounded_restore`:

- Setup: v1, then v2. Lance cleanup removed 1 old version, and compaction merged 3 fragments.
- A bounded restore through cycle 1 gives `restored_last=1:values=4/636,5/319:matches_key=true` before and after.
- The head restore of v2 still matches its key.

The cycle store keeps **every cycle's rows at the current head**. History does not live in old Lance manifests, so removing versions or compacting does not change what a cycle pin resolves **through today's unfiltered restore**.

This does not hold for every reader. Candidate 1's authority evidence, the version at which a frame was published, lives in the version history (C8, §3.2).

| what removes history | effect on a cycle pin | witness |
|---|---|---|
| Lance `cleanup_old_versions` / `cleanup_with_policy` | none | A4 |
| Lance `compact_files` | none | A4 |
| Deleting a cycle's rows at the head | **silent substitution** of an older cycle | D2-R9 A3 |
| Cleanup of transaction files | breaks the **retry window** of candidate 2 (§3) | I6 |
| Cleanup of versions that carry a publication position | **erases candidate 1's evidence**: after a race, cleaning up v2 makes the winner first visible at v3, and both cycle-2 frames read as non-authoritative though the rows remain | C8 |

Consequences:

- A `QueryReference` Strict pin on a **physical** Lance version (`temporal.rs:134`) is **not** retention-safe: cleanup deletes exactly those versions. A pin on a **cycle** (route version) is. This is INFERRED from A4 plus the source.
- The maintenance contract already declares no version cleanup. The EXO-511 plan (`exo511-compaction-middle-ground-v1.md` F3, `:14`) says "Every version is kept" and every version stays a valid `QueryReference::at` horizon (`:75`). That declaration lives in a plan, not in code: nothing refuses a cleanup, and nothing reports the boundary.

### 2.2 Required semantics vs existing witnesses

| required | existing witness | sufficient? |
|---|---|---|
| refuse an unsealed revision | none: D2-R9 A2 answers a pin at 5 with version 2 | **no** |
| detect missing data inside a cycle | per-cycle `batch_hash` over frame + canonical landings (`persist_sink.rs:392-410`) | **probably, for that cycle only** (INFERRED; `content_hash` is private) |
| detect a missing **whole** cycle | nothing per cycle. The **chain** of authoritative frames is a candidate witness: under §3's rule each authoritative frame lands at `base + 1`, and the next frame's base names the version it landed at. A hole breaks the chain | **candidate only**, not run |
| dependencies outside the cycle store | method by digest: refused on mismatch (F32 holds, D2-R8) | yes, for the method. Other external inputs (relation map, coordinates) are only revision numbers: identified, not certified |
| never substitute silently | violated by A2 and A3 | **no** |
| explicit, observable retention boundary | declared in a plan only (F3) | **no** |
| retention aware of outstanding executions | nothing. Candidate 2's retry needs the transaction history from the execution's read version onward (I6) | **no** |

**The cycle hash does not certify a bounded restore by itself.** It covers one cycle's own batch. It says nothing about whether every earlier cycle is present, and nothing about inputs outside the store.

A certificate needs three parts:

- per-cycle hash recomputation;
- an unbroken chain from genesis to the pin;
- digest checks for external dependencies.

The first two are built from state that already exists.

### 2.3 Retention without a hardcoded duration

The rule that follows from §2.1, I6 and C8 has three parts:

- **Row deletion of sealed cycles is forbidden** (the A3 hazard).
- **Lance version cleanup is permitted only below the oldest read version still referenced by an outstanding execution** (the I6 hazard).
- **If candidate 1 is the authority, no version that first published a frame may be cleaned up**, unless the publication position is first preserved elsewhere (the C8 hazard). Two ways to preserve it:
  - pair candidate 1 with candidate 2, so that no non-authoritative frame exists for the same id, and only stale fresh-id frames still need the position;
  - record the position, for example in a later cycle written by the same writer.

  Recording the position is new state. It is not proposed here. Otherwise, "keep every version" (EXO-511 F3) stops being a plan-level preference and becomes a correctness precondition.

The boundary is *the minimum read version over outstanding durable execution references*, not a duration. Executions already carry their read version: candidate 2 requires it (I7). That makes the boundary computable and observable: it is a version number, not a clock. Nothing computes it today.

## 3. B3: commit authority and stale-writer fencing

### 3.1 What Lance guarantees (IN SOURCE; source map in `receipts/d2r10/lance-commit-audit.md`)

- **Publishing manifest N+1 is create-if-absent.**
  - `ConditionalPutCommitHandler` writes with `PutMode::Create` (`lance-table/src/io/commit.rs:1745`). It is chosen for local files on non-Windows, s3, gs, az and memory (`:1271`, `:1347`).
  - Locally, object_store publishes with a hard link that fails on AlreadyExists.
  - The weaker handlers (`UnsafeCommitHandler`, `:1394`) give no such guarantee.
  - **Each version number therefore goes to exactly one commit.** This holds only for these stores.
- **The loser of the race rebases.**
  - Attempts are `max(num_retries, 1)`, with a default of 20 (`lance-table-runtime/src/commit/transaction.rs:368-372`).
  - Each attempt re-reads the intervening transactions and checks compatibility.
  - **Append against Append is compatible**: it is in the `Ok(())` arm at `conflict_resolver/check.rs:610-621`.
  - So a stale Append always lands, even with zero retries. This is B3.
- **Append idempotency** (`CommitBuilder::with_append_idempotency_property`; contract at `builder.rs:375-400`, mechanism at `transaction.rs:413-455`):
  - A same-valued Append committed after the submission's read version refuses the commit with `append_already_committed(v)`, and nothing is published.
  - A hole in the transaction history refuses the commit.
  - "First append wins even when the staged fragments differ."
- **Expected-version commit**:
  - `CommitTransactionOptions::with_expected_latest_version` gives one attempt and refuses unless latest equals expected (`transaction.rs:279`, `:320-330`, `:396-409`).
  - It is `pub` in `lance-table-runtime` but not reachable through `lance::dataset::CommitBuilder`, whose `table_view()` is `pub(crate)` (`lance/src/dataset.rs:538`).
  - It is mutually exclusive with append idempotency (`transaction.rs:299-305`).
  - **Not exercised here.**
- **Tags** (`tags().create`) are a create-if-absent name claim (`lance-table-runtime/src/refs.rs:161`, `:255`; test `lance/src/dataset/tests/dataset_versioning.rs:929`). They are not atomic with the Append.
- **UpdateConfig** has no fail-if-present mode.

**XLOG, MapLog, CycleWriter and seal publication.**

- XLOG has no commit point. Its `append` (`lance-graph-xlog/src/wide.rs:441-446`) is an in-memory delta log merged on read. It cannot fence anything.
- MapLog's seal is the `LanceCycleWriter` commit for the cycle (`dt64-lance/src/lib.rs:615-638`).
- The writer's fence compares against a cached head, and its fast path does not read (`cycle_sink.rs:855-872`).
- Its process-global `WriterClaim` (`:274-289`) is per process only.

**Every fence in the stack today is above Lance's commit point. None is at it.**

### 3.2 Candidate 1: authority by publication position (no new state)

**Rule.** A frame is authoritative iff both hold:

- Lance published it at exactly `base_version + 1`, so its commit was not rebased over another writer's commit;
- no earlier such frame exists for its cycle.

The rule separates the physical append, which may land, from the logical publication, which only the commit point decides. It reads nothing but Lance's own version history and the base every frame already records. A reader applies it in a separate process (`phase_authority`).

| test | schedule | writer reported | reader (authoritative = A) |
|---|---|---|---|
| **C1** concurrent conflicting (8 rounds) | A and B open on head 1; both released together; each offers a different cycle 2 | both `Committed`, at v2 and v3 in either order | the v2 frame **A**, the v3 frame **N**, in every round |
| **C2** stale after ownership transfer | A holds on head 1; B publishes cycles 2 and 3; A offers 2, then 4 | A: `Committed(v4,c2)`, then `Fenced(head4)` | B's v2 **A**; A's v4/b1 **N** |
| **C3** duplicate identical (8 rounds) | both freeze the same batch and are released together | both `Committed` (v2, v3) | same hash; v2 **A**, v3 **N** |
| **C4** crash before publication | A SIGKILLed while held; B publishes | A: nothing | B's v2 **A**, only frame |
| **C5** crash after publication | A publishes, then SIGKILLed; restart re-submits A's frozen batch, then another batch | `Reconciled(head2,c2)`, `HashConflict(c2)` | A's v2 **A** |
| **C6** non-authoritative data present | after C1's race | — | `scan_sealed` hands **4** cycle-2 landing rows to `restore`, both writers' |
| **C7** stale worker, fresh cycle | A holds on head 1; B publishes 2 and 3; A offers 4 (nobody took it) | `Committed(v4,c4)` | v4/b1 **N** |
| **C8** cleanup after a race | C1's race, then Lance cleanup of v2 (v1 and v3 kept) | — | **both** cycle-2 frames now first visible at v3: both **N**; rows still present. A gap witness |
| **C9** restored content (8 rounds) | C1's race, then the existing `scan_image(cycle 2)` | — | every row's payload is the **loser's** (the N frame's), in every round. A gap witness |
| **C10** reconciliation after C7 | C7, then a fresh writer re-offers cycle 4: first A's batch, then a different one | `Reconciled(head4,c4)`, then `HashConflict(c4)` | the only cycle-4 frame is A's **N**; nothing new lands. A gap witness |

Findings:

- **The existing writer reports `Committed` to the stale writer in C1, C2, C3 and C7.** The fact that decides authority (landed ≠ base+1) is in Lance's own return value, which the writer never compares.
- **Physically present non-authoritative data reaches the restore surface (C6), and it is what restore applies (C9).** `restore` takes the cycle list from `scan_sealed`, then reads each cycle through `sealed_image` (`lance-graph-dt64-lance/src/lib.rs:770-798`). `scan_image` scans every image row of the cycle in physical order into one map keyed by row (`lance-graph/src/graph/cycle_sink.rs:1200-1235`), so on a duplicate row the later physical payload wins. That is the rebased loser's. Filtering `scan_sealed` alone would make C6 report two rows while the restored values still came from the loser. W-2's gate is therefore a full restore whose payloads match the authoritative frame, not a row count.
- **Reconciliation is captured by a non-authoritative frame (C10).** `find_frame` returns the first frame row of the cycle without checking base or publication position (`cycle_sink.rs:591-627`). After C7 there is no authoritative cycle-4 frame, yet a fresh writer re-offering A's batch is told `Reconciled`, and a different batch is refused with `HashConflict`. So candidate 1 alone guarantees **at most one** authority, not **exactly one**: a stale fresh-id frame leaves zero, and poisons later reconciliation. Closing it needs either an authority-aware reconciliation read (W-1/W-3) or a refusal of the stale frame at the commit point (W-4).
- **Retention breaks the rule's evidence (C8).** Publication position is read from Lance's version history, so a cleanup that removes the publishing version makes the winner indistinguishable from a rebased loser. A4's cleanup-safety therefore holds only for today's unfiltered restore, not for a reader that filters by this rule (W-2). See §2.3.
- **Disable runs.** With the base+1 half removed, C7, C8 and C10 go red (`disable-base.log`). With the first-per-cycle half removed, everything stays green (`disable-first.log`): through this writer, every second frame of a cycle is also rebased, and a sequential re-offer is caught by reconciliation (D2-R9 B1).
  - So base+1 is the load-bearing half through the writer.
  - First-per-cycle guards only a path that bypasses reconciliation. I7 shows such a path exists in raw Lance.
- **Liveness, not safety.** A legitimate frame that is rebased over an unrelated commit (e.g. a maintenance version by another process) becomes non-authoritative. The EXO-511 maintenance runs in the sole writer between cycles, and a maintenance version adds no rows (`exo511 plan:75`). So the next cycle's base must be read after maintenance. That has to be guaranteed, not assumed.

### 3.3 Candidate 2: Lance append idempotency keyed by the cycle (commit-point fence)

Driven directly against Lance from separate processes (`idempotent_append.rs`). `LanceCycleWriter` does not use the option today.

| test | result (OBSERVED) |
|---|---|
| **I1** concurrent conflicting (8 rounds, committed together) | one `Ok(v2)` and one `Dup(v2)` in every round, either worker winning; only the winner's rows exist |
| **I2** stale after transfer | A's cycle 2: `Dup(v2)`. **A's cycle 4: `Ok(v4)` on base 1**: a stale base on a fresh id is NOT fenced |
| **I3** duplicate identical (8 rounds, committed together) | one `Ok(v2)`, one `Dup(v2)`; no physical duplicate |
| **I4** crash before | B `Ok(v2)` |
| **I5** crash after | a restart from the same read version gets `Dup(v2)`. **A different payload under the same key also gets `Dup(v2)`**: the primitive does not detect a payload conflict |
| **I6** retry across a retention gap | after version 2's history is cleaned up: `Commit conflict … Cannot check append idempotency`. Fails closed |
| **I7** retry from a later read version | **`Ok(v3)`: published again.** A retry must carry its original read version |

With the property removed, I1, I2, I3, I5 and I6 go red (`disable-idempotency.log`). I4 and I7 do not depend on it.

### 3.4 Verdict on B3

| candidate | concurrent conflict | stale, same id | stale, fresh id | duplicate | crash before / after | non-authoritative data at rest | conditions |
|---|---|---|---|---|---|---|---|
| plain Append (today) | **both land** | lands | lands | lands | — / reconciles | yes | — |
| 1: publication position | one authoritative | one | **fenced** (C7), but leaves **no** authority and captures reconciliation (C10) | one | ok / ok | **present, must be filtered**, in `scan_sealed` and in `sealed_image` (C6, C9) | atomic-create store; no foreign commits between base and publish; **the publishing versions retained** (C8) |
| 2: append idempotency | **one lands** | refused | **not fenced** (I2) | refused | ok / ok (Dup) | none for the same id | atomic-create store; every writer uses it; retry carries its original read version (I7); history retained from that version (I6); payload compared separately (I5) |
| 1 + 2 | one lands | refused | fenced | refused | ok / ok | only stale fresh-id frames, filtered | the union of the above |
| expected-version commit | not run | — | — | — | — | — | runtime-crate only; excludes idempotency |

**The required invariant holds for 1 + 2:** two conflicting frames cannot both become authoritative for the same cycle identity.

- Candidate 2 makes the loser fail at the commit point.
- Candidate 1 makes any rebased landing non-authoritative.

Neither needs a lease or a coordination service. Both rest on one premise: the object store's atomic create, which is the same premise every Lance version number rests on.

What remains open:

- whether stale **fresh-id** frames should also be refused at the commit point (the expected-version path, not exercised);
- making the writer *report* non-authority instead of `Committed`.

## 4. Intake identity

- **Source revision does not identify an operation.**
  - `FrameStore` deliberately treats re-sealing equal revisions as a new frame: `FrameRefusal::FrameResealed`, "re-sealing equal numbers is a new frame" (`dr.rs:366-385`, IN SOURCE).
  - D2-R8 D2 re-drove `source = 1` and it landed again.
  - An intentional repeated execution and a duplicate delivery have the same revisions.
- **An operation identity exists one layer up, as a pattern.**
  - OGAR `invoke_state.rs:1218-1230` derives `request_id = FNV-1a(ticket, handler, capability, params)`, deterministic over the issued ticket, the target and the payload.
  - Its module doc says the handler's dedupe key is the wire id (`:63-75`). The native intake carries no such identity today.

Proposed identity:

> `intake_id = H(source identity, operation ticket, target authority, method digest)`, with `payload_hash` held separately.

The source revision is not part of the identity. It is the staleness input.

The cases separate as follows:

| case | intake_id | payload_hash | source revision | required outcome |
|---|---|---|---|---|
| duplicate delivery | same | same | same | the committed identity, no new execution |
| intentional repeated execution | **new ticket** | any | any | a new execution |
| conflicting payload | same | **different** | any | refused (I5 shows Lance alone answers `Dup` here, so the stored hash must be compared) |
| stale source revision | any | any | **older than the target's applied revision** | refused or re-based by policy |
| re-drive after restart | same | same | same | reaches reconciliation **before** a new route version is claimed |

Reaching existing reconciliation first means the redelivery must be recognised before `MapTable::claim` takes a new version. Using candidate 2 with `intake_id` as the idempotency value would recognise it, but only at commit time, after a version was claimed. The source contract already allows an unapplied claimed route version to be left as a gap. `MapTable::claim` says "A claimed version that is never applied is a gap: no advance, no frame, nothing to replay" (`lance-graph-dt64/src/dr.rs:1037-1040`), and `advance_at` refuses only `version > current` and `version <= last`, never `version != last + 1` (`:1053-1069`). What is **not tested** is an end-to-end intake and resume across such a gap. So either:

- a lookup of `intake_id` in the committed transaction properties precedes the claim (a read of existing Lance data, not a new store); or
- the claim happens first, and a redelivery recognised at commit time leaves a gap, which the contract permits; an end-to-end witness of resume across that gap is still owed.

## 5. External effects

The recovered Microsoft K3 receipts and comparison are in AdaWorldAPI/durable-rs#11 (open, not merged when this was written). This document does not restate their results and nothing here depends on them.

Three identities must not be conflated:

- **Durable completion identity:** the execution identity (§4) plus "completed", recorded as an external observation through intake.
- **External effect identity:** the key the external system sees, if it accepts one. It can be derived from `intake_id` so that it is stable across redelivery.
- **Acknowledgement identity:** the transport's delivery or ack token (R1's ack-idempotency). It proves receipt of a message, never execution of an effect.

A completion record cannot close the crash window between a non-idempotent effect and its record; nothing local can. After recovery, a missing completion means **unknown outcome**. It stays first-class unless the external system answers a reconcile query keyed by the effect identity. No exactly-once claim is made. The idempotent-external case is at-least-once delivery made harmless by the external key.

## 6. Updated D3 decision matrix

No row is approved. Each row lists the owner and the gate that turns its witness green.

| # | change | owner | builds on | gate | status |
|---|---|---|---|---|---|
| H-1 | `restore_through` (bounded restore) | dt64-lance | `SealedImages` | D2-R9 A1 via the public API | ready |
| H-2 | refuse an unsealed pin | dt64-lance | `ReplayError` | D2-R9 A2 refuses | ready |
| H-3 | completeness certificate: per-cycle hash + authoritative chain + digests | dt64-lance, planner `persist_sink` | `batch_hash`, the §3 rule | D2-R9 A3 refuses; a missing whole cycle refuses | needs a chain falsifier first |
| H-4 | observable retention boundary = minimum outstanding read version; forbid sealed-row deletion; keep the publishing versions while candidate 1 is the authority | EXO-511 maintenance | Lance cleanup policy | I6 no longer reachable; A4 stays green; C8 not reachable | design only |
| W-1 | the writer compares the landed version with base+1 and reports non-authority; reconciliation (`find_frame`) reads only authoritative frames | lance-graph `LanceCycleWriter` | Lance commit return value | C1, C2, C3 and C7: the stale writer is told, not `Committed`; C10: a re-offer after C7 is neither `Reconciled` nor refused against the stale frame | ready |
| W-2 | readers and restore filter non-authoritative frames, in `scan_sealed` **and** `sealed_image` | dt64-lance `restore`, `scan_sealed`, `sealed_image` | the §3 rule | a full restore after C1, every round: rows and payloads match the authoritative frame (C9 turns red); C6: two rows, not four; C8 must refuse rather than drop the winner | ready after W-1 **and H-4** |
| W-3 | commit with append idempotency keyed by cycle, pinned to the frame's base | `LanceCycleWriter` | `with_append_idempotency_property` | I1/I3 through the writer; B3 refused | needs the I6/I7 retention and read-version rules (H-4) |
| W-4 | evaluate expected-version commit for stale fresh-id frames | `LanceCycleWriter` | `lance-table-runtime` `commit_transaction` | C7 refused at commit; C10 then has no stale frame to reconcile against | **unresolved**: not reachable through `lance`; excludes W-3 |
| I-1 | `intake_id` and `payload_hash` carried by the invocation; looked up before claim | dt64 `MapTable` / `MapLog` | transaction properties, OGAR `request_id` pattern | D2-R8 D2: no v2; a conflicting payload refused | **unresolved**: no end-to-end witness of resume across a claimed-version gap (the contract permits the gap) |
| A-1 | `GrantSource` reading `GroupRolePolicy::as_of(rev)`; bind the §1.2 decision tuple (principal, both grant revisions, guard source revision, and the gate's other inputs) to the execution; version the role→class grants | OGAR `ogar-rbac`, contract `action` | the versioned policy | historical admission re-derives; no decision persisted | ready |
| A-2 | re-check current authorization before every external effect, re-drives included | contract `commit_via` / `dispatch_via` | the same policy at its latest revision | F27 turns red | ready |
| E-1 | completion as an external observation through intake; unknown outcome first-class; reconcile capability on `EffectClass` | dt64 intake, OGAR | `EffectClass` | D2-R8 K3 reports unknown, no repeat | waits on I-1; Microsoft K3 comparison in durable-rs#11 |

## 7. Explicit unresolved obligations

1. **Atomic create is a premise, not a proof.** Every candidate in §3 relies on the store's create-if-absent; all tests ran on local disk. S3-compatible stores without conditional put (and the COS handler, which refuses) were not exercised.
2. **Stale fresh-id frames** land physically under every native candidate except the untested expected-version path (W-4). Under candidate 1 they leave a cycle with **no** authoritative frame and capture reconciliation (C10).
3. **A skipped route version** (claimed, never applied) is legal by contract (`dr.rs:1037-1040`), but resume across one has no end-to-end witness (I-1).
4. **Whole-cycle completeness** needs its own falsifier before H-3.
5. **The retention boundary** is computable but computed by nothing, and the maintenance contract's "keep every version" lives in a plan, not in code.
6. **No principal on the DT64 path.** `ExecPermit` has no issuer, so current authorization there is only as current as the caller's permit.
7. **K3 on the Microsoft side** is carried by durable-rs#11, not by this document.
8. **D2-R8 K1** still holds only by timing (Kimi's P2).
9. **Candidate 1's evidence is the version history.** Until H-4 keeps the publishing versions, or the position is preserved some other way, a cleanup can turn every frame of a cycle non-authoritative (C8).
10. **Overlap inside the commit handler is not forced** in these two-process races. The winner varies across rounds, which shows overlap at the commit call. The innermost put-if-not-exists race is pinned only by Lance's own in-process test.
11. **Restore applies the loser's payload today (C9).** W-2 must filter the image read, not only the landing scan, and its gate is a full restore compared with the authoritative frame.

## Reproduce

The probe uses path dependencies on sibling checkouts. For the exact resolution of these receipts, first check out lance-graph, OGAR and ndarray at the commits in `env.txt` beside this repository, then:

```bash
cd probes/d2r-restart
cp ../../receipts/d2r10/Cargo.lock.resolved Cargo.lock
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -- --nocapture --test-threads=1
```

Without the copied lockfile, `lance = "15.*"` resolves to the newest 15.x patch at run time.

The disable runs edit one line each:

- in `authority.rs`, the authority predicate `landed == base + 1 && first.insert(c)`, with one half removed at a time;
- in `idempotent_append.rs`, `.with_append_idempotency_property(KEY)`.
