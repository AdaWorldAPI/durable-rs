# D2-R12 — H2: a capture deferred past *v*+1, through the existing writer and restore

**Coordination:** EXO-552. The question is H2 from handback `cb36e45e`, read under review `e8f8f430`; claim `d9a785cb`.
**Status:** witness and documentation only. There is no production change, no new writer, resolver, generation mechanism or snapshot, and no D3 approval. MailboxFleet stays quarantined.

Grades:
- **OBSERVED**: run, with a receipt.
- **IN SOURCE**: read at the cited line.
- **INFERRED**: reasoning from observed rows, stated as such.
- **OPEN**: undecided.

## 0. Pins and receipts

| tree | revision |
|---|---|
| durable-rs | `claude/zen-curie-t86l7b` on main `5adaa8e` (#13 merged) |
| lance-graph | `075602c` |
| Lance | 15.0.0. The resolution is in `receipts/d2r12/Cargo.lock.resolved` |
| toolchain | rustc 1.100.1, from `probes/d2r-restart/rust-toolchain.toml` |

**The lock.** `receipts/d2r11/Cargo.lock.resolved` was missing one line: the probe's own `arrow-buffer` dependency, added with the D2-R11 transport ledger. `--locked` therefore refused it in a fresh container. The D2-R12 resolution is that file with the line restored, and nothing else changed. All runs below use `--locked` on the local filesystem object store.

| receipt | content |
|---|---|
| `run-deferred_capture.log` | H2-1 and H2-2: 2 passed |
| `disable-deferred-captures-eagerly.log` | H2-1 with the deferred arm capturing at *v*1: red (`Some(0)`, expected `Some(64)`) |
| `disable-retry-resamples.log` | H2-2 retrying with the re-sampled capture: red ("the retained capture reconciles") |

The probe is `probes/d2r-restart/tests/deferred_capture.rs`.

## 1. The question

D2-R11 §10.5 split the publication chain into five stages:

| stage | what it is |
|---|---|
| S1 | descriptor cast |
| S2 | owner-local capture |
| S3 | detached write buffer |
| S4 | allocation transfer |
| S5 | conditional manifest create |

Eager and deferred differ only in where S2 sits. H2 asks: if S2 is deferred past the owner's *v*+1 change, can the bytes still be published as cycle *v*? In other words, is "at least *v*" a lawful horizon for a frame labelled *v*? And does anything in the existing writer or restore notice?

The review's framing (`e8f8f430`) is the hypothesis under test. It is not taken as given here: the #2160 replay triple and the #878 sealed-predecessor contract forbid silently calling *v*+1 bytes "exact historical *v*". A cast may coalesce before a lawful capture, but a committed publication keeps its actual content and attribution.

## 2. H2-1: deferred capture through `MapLog`, `LanceCycleWriter` and `restore` (OBSERVED)

**The owner.** Tile 0 has 64 positions. Every id keeps one value for the whole run, `value(id) = id·7 + 3`, so **no value ever changes**. Only the map changes:

- *v*1 maps the positions to ids 100..163;
- *v*2 reverses that order. A reorder is a new generation in `TileLog` (`dr.rs:708-717`, IN SOURCE).

The lane holds `value(map[i])` at position *i*, so it is laid out by whichever map is in force.

**Three arms**, one dataset each. Every arm uses the production `MapLog::advance` / `advance_lanes` through a real `CycleWriter` and `LanceCycleWriter`, then reopens the store and runs `restore`. Only the moment at which the probe reads the owner's lane differs:

| arm | what *v*1 publishes | what *v*2 publishes |
|---|---|---|
| EAGER | map M1 + lane captured at *v*1, `layout(M1)` | map M2 + `layout(M2)` |
| DEFERRED | map M1 + lane captured **after** the owner applied *v*2's reorder, `layout(M2)` | map M2 + `layout(M2)` |
| COALESCED | map M1 only: the lane change is published once, at the cycle its bytes reflect | map M2 + `layout(M2)` |

**What a fresh reader sees.** "Exact *v*" pairs `scan_image(v)`, the bytes that single cycle published, with `MapTable::diagnose_at(v)`, the map at *v*. It counts the positions whose published value does not belong to the id that map puts there.

| arm | `restore` | head lane | exact *v*1 mislabelled | exact *v*2 mislabelled |
|---|---|---|---|---|
| EAGER | ok | `layout(M2)` | **0 of 64** | 0 |
| DEFERRED | **ok** | `layout(M2)`, identical | **64 of 64** | 0 |
| COALESCED | ok | `layout(M2)`, identical | no lane claim at *v*1 | 0 |

**Disable.** If the deferred arm captures at *v*1, its *v*1 count drops to 0 and the test goes red. So the count separates the two cases; it is not an artefact of the decoding.

### What this shows

1. **Nothing in the existing path detects a deferred capture (OBSERVED).**
   - `restore` accepts all three stores without a `ReplayError`.
   - The head lane, the only lane state `Restored::lanes` returns, is byte-identical across the arms.
   - A reader of the head cannot tell the arms apart. The writer cannot either: the bytes it hashes are just bytes.
2. **The deferred arm breaks the correspondence at *v*1, not just its freshness (OBSERVED).** No value changed in this run, yet all 64 positions read wrong at exact *v*1. The frame labelled *v*1 pairs *v*1's map with *v*2's layout.
   - This contradicts `dt64-lance`'s own stated contract (IN SOURCE, `lib.rs:37-41`): "the values, their presence and any map change land at one route version".
   - The contract is stated but not enforced: no check compares a lane's layout with the map of the cycle it lands in.
3. **So "at least *v*" is not a lawful horizon for a frame labelled *v* under the existing contracts (INFERRED from 1 and 2).** It is undetected, and it mislabels exact history. This agrees with review `e8f8f430` and does not change it.
4. **The lawful deferred form already exists in the API (OBSERVED, COALESCED).** Publish the change at the cycle whose state the capture reflects; earlier cycles publish nothing for that lane.
   - Exact *v*1 then has **no** lane claim, an honest absence rather than a false value, and the head is identical.
   - This is "coalesce before a lawful capture/seal": the cast order (the owner changed the lane at *v*1) and the sealed publication (first published at *v*2) differ, and the record says so.
   - Whether consumers may accept that absence at exact *v*1 is an owner decision (§5, T2′).
5. **`batch_hash` is a correct hash of mislabelled bytes.** The deferred *v*1 frame carries a valid hash over the bytes it holds. This supports the T4 regrade in D2-R11 §10.5: the hash attests content and its identity inputs, not semantic generation.

## 3. H2-2: a retry through one real `LanceCycleWriter` (OBSERVED)

This is the bounded follow-up the #13 handback named. One cycle's capture is frozen (`DetachedCycleBatch::freeze`) and committed through `WalSink::commit_cycle`. The acknowledgement is then treated as lost, and the owner has moved on:

| re-submission | outcome | head |
|---|---|---|
| the **retained** capture (`clone` of the frozen batch) | `Reconciled { cycle: 1, batch_hash: h }` | unchanged |
| a capture **re-sampled** from the owner's later state, same cycle and frame | `Err(HashConflict { stored: h, offered: h′ })` | unchanged |

The store's image of cycle 1 afterwards is the first capture (`0xAA`), not the re-sampled bytes (`0xCC`).

**Disable.** Retrying with the re-sampled batch instead of the retained one turns the test red at "the retained capture reconciles".

**What this shows.** The existing `(cycle, batch_hash)` reconciliation already enforces DRF §6.4 ("an ambiguous commit reconciles using the same frozen batch, never newly sampled mutable SoA bytes"):

- a retry with the captured bytes is idempotent;
- a retry with re-sampled live bytes fails closed instead of overwriting or appending.

No new mechanism is needed for that rule.

## 4. Evidence limits

- **The capture is the owned `Vec` path.** H2-2 retains an owned `DetachedCycleBatch`, not an Arrow buffer adopted by `Buffer::from_vec`: `LanceCycleWriter` takes no Arrow buffer without a production change. Whether Lance's write path leaves an adopted buffer intact for a second attempt stays **unverified**. D2-R11 G1 shows only that retaining it is free.
- **The lost acknowledgement is simulated** by re-submitting after a successful commit. `CycleWriter`'s own `seal_cycle` retry path and a real ambiguous I/O outcome were not exercised.
- **The setup is minimal:** one process per arm, one W64 tile, `u32`, the local filesystem, and a reorder with no value change. Value changes would add mismatches; a pure extension of the map would leave the old positions in place and could hide a deferral at those positions. That was not measured.
- **The deferral is simulated, not built.** The deferred arm stands for the S2-after-S1 case of §10.5 by passing the owner's later lane to `advance_lanes`. No deferred-capture mechanism exists, and none is proposed.

## 5. OPEN, and the next question

- **T1, the capture point, and T3, the generation label, stay OPEN.** H2-1 narrows them:
  - A deferred capture may only carry the label of the cycle whose state it reflects.
  - The owner records no byte revision (`mailbox_soa.rs:241-242`, D2-R11 §10.5). So the label must come from **the cycle at which S2 runs**, under the owner's `&mut` or a lent `Published`.
  - Which existing invocation supplies that cycle at a deferred S2 is the source-composition question for T1/T3.
- **T2′ (owner decision):** under the coalesced form, may exact history at the earlier cycle answer "not published" for a lane the owner had already changed?
- **Detection (OPEN, not proposed):** the one-route-version contract (`lib.rs:37-41`) is stated but unchecked. Whether `restore`, or the cycle that lands a lane, should check the lane's layout against its cycle's map belongs to the DR and lane owners. It is not a transport decision, and no detector is built here.
- **Next question for another session:** at a deferred S2, which existing value names "the cycle whose state this capture reflects"? Candidates:
  - the owner's `current_cycle` at S2, which `mailbox_soa.rs:241-242` says is not a byte revision;
  - `MapTable::claim` at S2, a route version;
  - the descriptor's cycle from S1, which would mislabel, per H2-1.

  The question needs a source read of who claims the route version when the lane bytes are captured.

## Reproduce

```bash
cp receipts/d2r12/Cargo.lock.resolved probes/d2r-restart/Cargo.lock
```

```bash
cd probes/d2r-restart && CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked --test deferred_capture -- --nocapture --test-threads=1
```

The lance-graph checkout must sit at `075602c` beside this repository, as for D2-R8 through D2-R11.
