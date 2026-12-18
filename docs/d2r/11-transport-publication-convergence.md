# D2-R11 — shared durable-transport and publication convergence ledger

**Coordination:** EXO-555 / EXO-552  
**Source pin:** `AdaWorldAPI/lance-graph@719c575f50399711e9e563f89cc4a88a80eae560`  
**Status:** source-audited evidence only; no production change, no reference-fork change, no D3 approval; `MailboxFleet` is quarantined, and the original one-writer `BatchWriter` / `cast_on_behalf` / post-write `try_advance_phase` contract remains authoritative  
**Ownership boundary:** Flow owns relational commutation. This ledger consumes Flow's byte-chain handoff and does not repeat or extend the relational investigation.

For compact citations below, `LG:` means a path at the exact source pin above. The browsable base is:

`https://github.com/AdaWorldAPI/lance-graph/blob/719c575f50399711e9e563f89cc4a88a80eae560/`

Grades are **OBSERVED** (read at the pin), **INFERRED** (reasoning from observed facts), **PROPOSED** (a future evidence gate, not built), and **UNVERIFIED** (not established here). Historical test and timing statements are identified as repository records, not as executions by this leg.

## 1. Convergence verdict

1. **OBSERVED — both initial lane-encoding materializations happen before `try_submit`.** `LaneValues::payloads` first collects the whole lane into a temporary LE `Vec<u8>`, then allocates one 512-byte `Vec<u8>` per chunk and copies each chunk into it. `MapLog::advance_inner` completes this work while building `casts`, then calls `submit`, which calls `CycleWriterHandle::try_submit`. Therefore neither copy can be justified as work deferred to the asynchronous writer or as a consequence of Arrow encoding.  
   Evidence: `LG:crates/lance-graph-dt64-lance/src/lib.rs:109-152,503-541,615-632`; `LG:crates/lance-graph-supervisor/src/cycle_writer.rs:173-197`.

2. **OBSERVED — `try_submit` itself moves the cast vector; it does not clone payload bytes.** The queue handoff is non-blocking and returns a `SealTicket`. The background `CycleWriter` subsequently calls the existing `seal_cycle` sequentially through its one owned sink.  
   Evidence: `LG:crates/lance-graph-supervisor/src/cycle_writer.rs:128-139,166-197,255-297,300-354`.

3. **OBSERVED — the documented descriptor model was not realized because its live plumbing was never connected.** The repository explicitly calls it `DECLARED`, `UNWIRED`, `declared-but-unbuilt`, and `implementation debt / interim wiring`. `BatchWriter<P>` is descriptor-capable, and examples/tests use mailbox-less row-range descriptors, but the supervisor seam is concrete `BatchWriter<Vec<u8>>`, `SweepSlot.payload` is `Vec<u8>`, and no live persistence caller reaches `NodeRowPacket::as_le_bytes`.  
   Evidence: `LG:crates/lance-graph-planner/src/batch_writer.rs:12-20,30-39,95-107,132-180`; `LG:crates/lance-graph-supervisor/src/cycle_driver.rs:337-393`; `LG:crates/lance-graph-planner/src/persist_sink.rs:165-194`; `LG:docs/lotus/SEAL-FINALIZATION-MAP.md:141-162`; `LG:docs/lotus/CASCADE-ACCUMULATED-SEAL-SPEC.md:80-128`; `LG:.claude/board/entries/2026-09-23-freeze-at-64k-is-hash-and-copy-not-order.md:20-34`.

4. **INFERRED — this is unfinished caller/sink migration, not evidence that descriptor transport failed a technical gate.** The history records the zero-copy ruling, repeated unwired-status audits, and later connection of DR/lane callers to the already-byte-based `CycleWriter`. No inspected source or commit records an experiment showing that descriptors could not preserve fire-and-forget. The earlier owner/source-resolver framing and the subsequent **BLOCKED BY QUARANTINE** conclusion for the whole detached path are both withdrawn: the original contract already has one owner-paired `BatchWriter` path and does not need `MailboxFleet`.

5. **OBSERVED + INFERRED — #2160 borrows, canonical geometry, and sole SoA ownership provide necessary native facts, but are not sufficient detached native transport.** They supply owner identity, checked lane addresses, zero-copy borrows, and durable widths while the caller supplies the live source and frame. They do not make those borrows transferable after the owner publication ends. In addition, the documented `NodeRowPacket` is over contiguous `[NodeRow]`, whereas the real `MailboxSoA` explicitly owns separate SoA columns. The exact limits must not be hidden behind the phrase “zero-copy descriptor.”  
   Evidence: §§4–5 and §8 below.

6. **OBSERVED — durability reconciliation, authoritative publication, and restart reconstruction already have a separate cycle-store boundary.** Nothing in this byte-chain finding requires moving those concerns into native lane transport or introducing snapshot isolation, frozen generations, MVCC, another owner, or another writer.  
   Evidence: §6 below.

## 2. Exact copy and byte-work ledger

`C` is the number of artifact casts and `D` the number of final dirty image rows. The table separates a semantic requirement from a requirement of the current implementation.

| id | stage and exact operation | when it runs | classification / burden of proof |
|---|---|---|---|
| T0 | `LaneValues::{U64,U32,I32}` holds borrowed slices | caller, before submission | **OBSERVED:** no payload copy in this type. This is the native input that the current encoder consumes. `LG:crates/lance-graph-dt64-lance/src/lib.rs:109-117`. |
| C1 | `v.iter().flat_map(|x| x.to_le_bytes()).collect()` creates the full-lane temporary `bytes: Vec<u8>` | caller, before `try_submit` | **OBSERVED:** first full-lane materialization. **INFERRED:** LE durable representation is needed eventually, but this full-lane temporary is a choice of the current encoder, not a requirement of queue transfer, fire-and-forget, coalescing, or Arrow. `LG:crates/lance-graph-dt64-lance/src/lib.rs:136-143,503-540`. |
| C2 | For every 512-byte chunk: `vec![0u8; CAST_BYTES]` followed by `p[..c.len()].copy_from_slice(c)` | caller, before `try_submit` | **OBSERVED:** second encoding materialization; it also zero-pads the final partial chunk. **INFERRED:** the current `SweepSlot<Vec<u8>>` / `FixedSizeBinary(512)` ABI requires fixed-width bytes at the store boundary, but does not establish that this owned copy must be made eagerly on the resident path. `LG:crates/lance-graph-dt64-lance/src/lib.rs:144-152`. |
| M0 | `BatchWriter::drain_pending_payloads`, `collect_casts`, and `try_submit` move `P` / `Vec<SweepSlot>` | caller | **OBSERVED:** these handoffs do not themselves clone `Vec<u8>` payloads. The two initial copies have already happened in the DT64-Lane caller. `LG:crates/lance-graph-planner/src/batch_writer.rs:174-181`; `LG:crates/lance-graph-supervisor/src/cycle_driver.rs:357-393`; `LG:crates/lance-graph-supervisor/src/cycle_writer.rs:173-197`. |
| C3 | `let frozen = casts.clone()` in `seal_cycle` | background writer, after `try_submit` | **OBSERVED:** deep-clones each `SweepSlot`, including its payload `Vec<u8>`, before `persist_cycle` consumes the original. On success the cache is dropped; on failure it is returned in `SealFailure`. **OBSERVED:** source calls this the price of an optional byte-identical retry cache and says deterministic regeneration is also correct where the outcome is provably unpublished. **INFERRED:** not required by fire-and-forget or Arrow. Ambiguous-outcome recovery still requires resubmitting the same frozen batch identity; that policy remains at the cycle-store boundary. `LG:crates/lance-graph-supervisor/src/cycle_driver.rs:412-425,434-486`; `LG:crates/lance-graph-supervisor/src/cycle_writer.rs:322-347`. |
| C4 | `DetachedCycleBatch::freeze`: `image.insert(s.row, s.payload.clone())` | background writer, inside `persist_cycle` | **OBSERVED:** clones each artifact cast payload while constructing a second owned representation, `BTreeMap<u64, Vec<u8>>`, alongside `landings: Vec<SweepSlot>`. Repeated same-row inserts clone superseded values too, although only the last value survives in the map. **INFERRED:** stable ordering and last-in-stream-order coalescing are semantic requirements; this payload clone is a requirement of the current dual-owned representation, not of coalescing itself and not of Arrow. `LG:crates/lance-graph-planner/src/persist_sink.rs:345-390,580-633`. |
| H1 | `content_hash` walks canonical landing metadata and every canonical payload byte | background writer | **OBSERVED:** a byte traversal, not another `Vec` copy. It hashes all canonical landings, including superseded same-row intermediates. **OBSERVED:** the repository's register-grid ruling separately proposes changing this identity scheme; this leg does not implement or approve that plan. `LG:crates/lance-graph-planner/src/persist_sink.rs:392-429`; `LG:docs/lotus/SEAL-FINALIZATION-MAP.md:40-67,157-173`. |
| C5 | `FixedSizeBinaryBuilder::with_capacity(...,512)` and `payload.append_value(image_payload)` for each final image row | background Lance writer | **OBSERVED:** the Arrow schema is nullable `FixedSizeBinary(512)`; landing rows have null payloads and only final image rows append bytes. **INFERRED:** this is the physical Arrow encoding membrane and is the justified place to pay the current serializer's byte cost. It cannot justify C1–C4 upstream. The exact arrow-rs internal memcpy implementation was not separately audited here. `LG:crates/lance-graph/src/graph/cycle_sink.rs:102-146,485-587`. |
| R1 | `scan_image`: `payload.value(i).to_vec()` into `BTreeMap<u64, Vec<u8>>`; `lanes_of` decodes owned lane values | explicit restore/restart read | **OBSERVED:** reconstructs owned state from durable images. This is not normal fire-and-forget processing and does not, by itself, create a second semantic resident owner. `LG:crates/lance-graph/src/graph/cycle_sink.rs:1197-1235`; `LG:crates/lance-graph-dt64-lance/src/lib.rs:690-703,767-809,948-1022`. |

### Copy-chain conclusion

**INFERRED:** C1 and C2 are synchronous encoding costs of the current byte-based producer; C3 is the current retry-cache cost; C4 is the current owned-image implementation cost; C5 is the current physical Arrow encoding boundary; R1 is restart reconstruction. Grouping them all as “async transport copies” would be incorrect.

**OBSERVED:** the background-writer change deliberately moved the unchanged seal work—fold copy, hash, retry clone, and commit—off the thought loop. That improves latency but does not remove the copies.  
Repository history: `1b52788419fe07a0c4938732204de4e8a6fd3902` (“background cycle writer — seal off the thought loop”).

## 3. Why the descriptor model remained unrealized

### 3.1 Repository-documented chronology

| date / revision | observed record |
|---|---|
| 2026-07-02, `9dfaf407ae29bd0a3a1701dbdfcc2dddfdc3d573` | Addendum-6 ruled that cast carries a descriptor, deltas remain in SoA, and the sink uses `NodeRowPacket::as_le_bytes` at flush. |
| 2026-07-02, `e0027b02cd14e13e0cbea1277b1bdf5b18db1d98` | Addendum-7 retracted Addendum-6's mutation freeze. Casting never refuses; the sink reads the live store and naturally coalesces earlier intents. Thus the descriptor model does **not** depend on frozen generations or snapshot isolation. `LG:.claude/v3/INTEGRATION-PLAN.md:265-308`. |
| 2026-07-27, `ffca104fedc26f03e79d3d0c57f6680fec072ecd` | `batch_writer` was explicitly downgraded to `DECLARED / UNWIRED`; its current source still records zero production `cast()` call sites in that status note. This is a documentation correction, not a descriptor implementation. |
| 2026-08-19, `7267ec927a3d5e30f62914733d45e591055ea23c` | The register-grid archaeology found the zero-copy substrate `EXISTS ... UNWIRED`, called `BatchWriter<Vec<u8>>` plus byte-cloning freeze interim wiring, and found no live `as_le_bytes` caller. `LG:.claude/board/entries/2026-08-19-e-lotus-is-a-register-grid-not-a-byte-grid-1.md:25-36`. |
| 2026-09-23 | The freeze measurement calls the descriptor `declared-but-unbuilt` and says replacing the copy with row-range descriptors is a working model, not built. `LG:.claude/board/entries/2026-09-23-freeze-at-64k-is-hash-and-copy-not-order.md:20-34`. |
| 2026-09-24, `1b52788419fe07a0c4938732204de4e8a6fd3902` | The background `CycleWriter` reused the unchanged byte-based `seal_cycle`; it moved C3/C4/H1/C5 off-loop rather than realizing descriptors. |
| 2026-11-29 / 2026-12-03, `d38d1b23881201dcbd99d79eeeeb4f0d165c8b64` / `137c59a8b36b0fa3eba3304a3afb49abe0e388cf` | Bound lane values and native-width `u32`/`i32` tiles were connected to the existing `MapLog` / `CycleWriter` byte-cast mechanism. These changes added durability coverage and width fidelity, not descriptor transport. `LG:.claude/board/entries/2026-11-29-d-dt64-lane-values-land-with-the-advance.md:11-26`. |

### 3.2 Direct answer

**OBSERVED:** no inspected record says descriptor transport was rejected because fire-and-forget, Rust ownership, Lance, or Arrow made it impossible. The repository repeatedly says the contract is unbuilt and the bytes are interim.

**INFERRED:** the immediate cause is that production integration continued through concrete byte payloads while descriptor examples and the generic writer were never migrated through `collect_casts` → `SweepSlot` → background seal → Arrow flush. Later work optimized placement of the byte work and added more byte-producing callers, leaving the declared descriptor seam unwired.

**UNVERIFIED:** whether an out-of-tree implementation attempt encountered a separate technical blocker. No such blocker is evidenced by the inspected in-tree history.

## 4. What the existing native contracts provide—and what they do not

| existing contract | observed capability | transport limit at this pin |
|---|---|---|
| Sole `MailboxSoA<N>` ownership and `cast_on_behalf` | The mailbox owns its columns; `cast_on_behalf` derives `on_behalf` from `self.mailbox_id()`, preserving owner pairing without putting an owner field in the DTO. `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:14-27,58-153,776-812`. | This proves owner pairing at cast, not deferred owner reacquisition. `CycleWriter` currently receives only its sink and queued owned jobs. No resolver may be inferred from the pairing. |
| `BatchWriter<P>` and descriptor prior art | Generic payload staging is content-blind. Examples use `RowSpanDescriptor { row_lo,row_hi,cycle }`; tests use `DirtyRange { first_row,rows,cycle }`. Ownership rides the cast pairing. `LG:crates/lance-graph-planner/examples/blw_rows.rs:521-538,1085-1143`; `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:1817-1877`. | These are examples/tests. The supervisor drain accepts only `BatchWriter<Vec<u8>>`; the descriptor never reaches the durable sink. |
| `LaneBinding` / `LaneAddr` | Binding carries route, frame, scope, selection coordinate space, field references, and `(field,LaneAddr)` mappings, never values. It can be kept in a `MapTable`; `addr(field)` returns the resolved address. `LG:crates/lance-graph-dt64/src/lane.rs:28-43,255-278,390-420`. | `MapLog::advance_lanes` reduces this to `addr.lane: u16` plus caller-supplied `TileId` and borrowed values for immediate encoding. It does not submit the binding, coordinate space, source, or frame store to the writer. `LG:crates/lance-graph-dt64-lance/src/lib.rs:421-450,503-540`. |
| #2160 `borrow_all_at` | Validates the binding and current frame, returns borrowed lanes one at a time, and returns the original positions without allocation, preserving order/repeats. `LG:crates/lance-graph-dt64/src/lane.rs:829-874,901-935`. | The returned `PresentLanes` borrows both the binding and source. It is not an owned, `'static` queued transport value. It proves native access while the source borrow is valid, not asynchronous resolution after the call returns. |
| `MailboxLanes` | Lends real `MailboxSoA` columns through `LaneRef` without copying. `LG:crates/lance-graph-mailbox-lanes/src/lib.rs:159-173,297-334`. | Each socket has a unique `coordinates` identity; addresses from another publication/socket are refused. A descriptor cannot assume that a bare lane number remains resolvable after that socket is gone. `LG:crates/lance-graph-mailbox-lanes/src/lib.rs:156-185,223-231,320-323`. |
| Canonical `NodeRow` geometry | `NodeRow` is locked to `16|16|480 = 512` bytes; `NodeRowPacket` exposes a contiguous `&[NodeRow]` as LE bytes without allocation. `LG:crates/lance-graph-contract/src/canonical_node.rs:837-900,1800-1898`. | The real `MailboxSoA` explicitly stores separate SoA columns and says it is **not** a deprecated `Vec<NodeRow>`. No `SoaEnvelope` implementation for `MailboxSoA` exists at this pin. Canonical width alone therefore does not supply a borrowed contiguous packet from the real owner. `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:135-176`; `LG:crates/lance-graph-contract/src/soa_envelope.rs:170-216`. |
| DT64 512-byte cast geometry | A DR64 map tile or 64 `u64` lane values occupy 512 bytes; narrower 256-value lanes use two casts. This supplies durable chunk geometry. `LG:crates/lance-graph-dt64-lance/src/lib.rs:28-49,71-117`. | `CAST_BYTES == NODE_ROW_STRIDE == 512` does not make a lane chunk a canonical `NodeRow`. The two layouts and their transport descriptors must not be conflated. |

### Sufficiency answer

**OBSERVED + INFERRED:** existing contracts provide owner identity, native addresses, checked borrows, and physical widths. The original persistence contract pairs the descriptor with its sole owner at cast, stages it in the one `BatchWriter`, reads live state at flush, and applies the paired owner-side `try_advance_phase` only after a successful write while other thinking continues. The current byte-only supervisor adapter does not implement that descriptor flush; this is unfinished wiring, not a requirement for `MailboxFleet` or another owner-resolution authority.

**OBSERVED:** the borrowed packet itself is deliberately not `Clone`/`Copy`; its contract says a borrow must not escape its mailbox and that work elsewhere takes an address and resolves it against the corpus there. This rules out merely stuffing `NodeRowPacket<'a>` or `PresentLanes<'_, '_>` into the Tokio queue. It is not evidence that the current detached writer already has such a corpus or a lawful invocation into it.  
Evidence: `LG:crates/lance-graph-contract/src/canonical_node.rs:1812-1833`.

## 5. Exact unwired boundaries and quarantine disposition

The following are observed code boundaries and dependency findings, not a proposal for a replacement architecture:

1. **Descriptor erasure at the supervisor adapter.** `collect_casts(writer: &mut BatchWriter<Vec<u8>>, ...)` constructs concrete `SweepSlot { payload: Vec<u8> }`. Generic descriptors stop here.  
   `LG:crates/lance-graph-supervisor/src/cycle_driver.rs:337-393`.

2. **Concrete owned payload throughout seal/freeze.** `SweepSlot.payload`, `DetachedCycleBatch.landings`, and `DetachedCycleBatch.image` all require owned bytes. `persist_cycle` tests payload emptiness, freezes owned artifacts, and passes the owned batch to `WalSink`.  
   `LG:crates/lance-graph-planner/src/persist_sink.rs:165-194,345-390,580-633`.

3. **No owner/source capability in background seal.** `seal_cycle` takes `&mut S`, `CycleFrame`, and `Vec<SweepSlot>`; it has no owner, `LaneSource`, `LaneBinding`, `FrameStore`, or resolution callback. `CycleWriter::run` calls it with only `&mut self.sink`, the frame, and `job.casts`. The quarantined supervisor fleet appears elsewhere in the driver; that is dependency identification only, not architectural precedent.  
   `LG:crates/lance-graph-supervisor/src/cycle_driver.rs:434-460`; `LG:crates/lance-graph-supervisor/src/cycle_writer.rs:300-347`.

4. **No live real-owner envelope at the Lance membrane.** At the pin, the only non-test production `SoaEnvelope` implementation found is `NodeRowPacket<'a>` over `[NodeRow]`; `MailboxSoA` has none. `NodeRowPacket::new` has other callers (including contract OCR and the deprecated symbiont bridge), but no cycle-writer caller reaches it.  
   `LG:crates/lance-graph-contract/src/canonical_node.rs:1800-1898`; `LG:crates/lance-graph-contract/src/ocr.rs:218`; `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:135-176`; `LG:docs/lotus/SEAL-FINALIZATION-MAP.md:149-155`.

**Disposition (OBSERVED + INFERRED):** the current byte-only signatures do not implement the documented live-state flush. That is a localized unwiring/deviation from the original one-writer contract, not an architectural blocker. The correction is to preserve `cast_on_behalf` → `BatchWriter<P>` descriptor staging → live-state flush/coalescing → successful-write paired `try_advance_phase`, without introducing `MailboxFleet`, a new resolver, snapshot, frozen generation, second owner, second writer, or persistence carrier. Production implementation remains unapproved.

## 6. Fire-and-forget and publication remain at the existing boundary

- **OBSERVED:** `try_submit` is queue submission, not durable completion. `SealTicket` resolves later. One `CycleWriter` future owns the sink and seals in submission order, framing each cycle on the previous observed head.  
  `LG:crates/lance-graph-supervisor/src/cycle_writer.rs:22-57,134-197,255-354`.

- **OBSERVED:** `MapLog::advance_inner` submits and returns the claimed route version. `settle` polls resolved tickets without waiting and applies only successful advances; failures remain governed by the existing poison/divergence rules.  
  `LG:crates/lance-graph-dt64-lance/src/lib.rs:503-559,580-632`.

- **OBSERVED:** normal commits construct and append an Arrow `RecordBatch`; they do not read the just-written payload back to make forward progress. `scan_sealed` reads landing metadata only and returns empty payload vectors. `timeline` projects frame metadata only.  
  `LG:crates/lance-graph/src/graph/cycle_sink.rs:485-587,1059-1194`.

- **OBSERVED:** payload readback is through `scan_image` / `SealedImages`, used by explicit `restore`. Restart reconstruction and overlap/reconciliation policy therefore remain outside native transport.  
  `LG:crates/lance-graph/src/graph/cycle_sink.rs:1197-1235`; `LG:crates/lance-graph-dt64-lance/src/lib.rs:690-809`.

- **INFERRED:** non-blocking submission and zero-copy production are separate obligations. The current handle satisfies the former after C1/C2 have already been paid; it does not make those pre-submit copies architecturally necessary.

- **OBSERVED — implemented byte-path ordering:** values are encoded into owned bytes before `try_submit`; the submitted cycle seals those bytes. A later resident mutation is not reflected in that already-submitted batch unless another cast/cycle carries it. `CycleWriter` orders cycle seals and base versions, not arbitrary owner mutations.  
  `LG:crates/lance-graph-dt64-lance/src/lib.rs:109-152,503-541`; `LG:crates/lance-graph-supervisor/src/cycle_writer.rs:29-39,300-354`.

- **OBSERVED as historical design, not current implementation:** Addendum-7 defines the intended descriptor operation as reading the live backing store at flush. One physical row flush then satisfies earlier stacked intents, last-state-wins is the replay target, and the move log retains ordered history. Because descriptor flush is unwired, this is not a promise made by the current byte path. No general “state at cycle boundary” guarantee is claimed.  
  `LG:.claude/v3/INTEGRATION-PLAN.md:292-308`; `LG:.claude/v3/knowledge/d-mbx-a6-owner-consume-and-persistence.md:20-46`.

- **OBSERVED in a source test, not executed here:** the crash-after-cycle-2-seal/before-apply case starts recovery from the cycle-1 watermark and proves the later landing is not skipped: exactly one transition is applied, owner 5 reaches `Evaluation`, and its watermark becomes `Some(1)`. The call through `recover_fleet` identifies an existing quarantined recovery dependency; it is not descriptor-resolution precedent and does not alter the one-writer fire-and-forget contract.  
  `LG:crates/lance-graph-supervisor/src/cycle_driver.rs:1484-1511`.

No B3, writer-topology, reconciliation, or restart-overlap conclusion from D2-R10 is changed by this ledger.

## 7. Shared handoff and convergence conditions

### For CC (EXO-555)

This leg contributes a retraction and a usable boundary, not a request for another architecture. Do not adopt `MailboxFleet` as descriptor authority, extend it, add dependencies on it, or route native landing/deferred persistence through it. Do not replace it with another fleet, registry, resolver authority, or ownership abstraction. Preserve the original one-writer `BatchWriter` contract and its owner-paired post-write transition. The current byte-only unwiring is not an architectural blocker. D3 production implementation remains unapproved.

### For Flow (relational commutation)

This leg consumed the supplied byte-chain handoff and did not reopen relational composition. The reusable native facts are source-owned addressing, current-frame validation, and in-place `borrow_all` access. They already exist independently of tuple materialization. Nothing here requires a tuple carrier, global-ID round trip, Cube-owned persistence columns, or native landing through the quarantined fleet.

### Constraints other sessions can apply directly

1. Treat `BatchWriter::resolve_owner` only as the existing `MailboxId → MailboxId` delegation cache. It neither returns nor lends an owner object.
2. Keep `Published`, `NodeRowPacket`, `PresentLanes`, and publication-scoped `LaneAddr`/`LaneBinding` values inside their lawful source/frame lifetime. Do not queue them as context-free durable descriptors.
3. Classify resident zero-copy access, descriptor transport without payload copies, and Arrow physical encoding separately. None proves either of the others.
4. Preserve the actual pre-submit byte semantics and the historical live-flush design as distinct claims. Do not call the former “live state at flush.”
5. Do not add `MailboxFleet` to descriptor transport. Keep one writer, owner pairing through `cast_on_behalf`/`BatchWriter`, live-state flush/coalescing, and the paired post-write `try_advance_phase`; the thinker does not wait for persistence.

## 8. Recovered Contract/Planner lineage

### 8.1 Delegated ownership is established at cast, not recovered at flush

**OBSERVED:** Addendum-6's original payload is `(mailbox, dirty row-range, cycle) + intent moves`; deltas stay in the SoA and the intended sink reads at flush. The later executable examples refine the DTO to owner-free `RowSpanDescriptor { row_lo, row_hi, cycle }`, while `MailboxSoA::cast_on_behalf` derives `on_behalf` from `self.mailbox_id()`. `owner_adapter::emit_bootstrap_intent` rebinds only the bootstrap owner/cycle sentinel and refuses to re-own an already-owned move. Thus the original lineage proves owner-descriptor pairing at cast and ordered descriptor drain, not owner-object recovery after the cast scope ends.  
Evidence: `LG:.claude/v3/INTEGRATION-PLAN.md:265-308`; `LG:crates/lance-graph-planner/examples/blw_rows.rs:521-538,1085-1143`; `LG:crates/lance-graph-planner/src/owner_adapter.rs:54-100`; `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:776-812,1817-1877`.

**OBSERVED:** `BatchWriter::resolve_owner` accepts a closure returning another `MailboxId` and caches that ID. Its source calls this the W1c delegation cache. It is not a `MailboxSoA` lookup, source borrow, frame witness, or flush resolver.  
Evidence: `LG:crates/lance-graph-planner/src/batch_writer.rs:92-107,152-181`; `LG:.claude/v3/knowledge/mailbox-kanban-model.md:69-86`.

### 8.2 Facet and envelope geometry carry no deferred owner capability

**OBSERVED:** the V3 facet has a fixed 16-byte stride—4-byte class/address prefix plus 12-byte content-blind payload. Slot purity forbids putting ownership into a facet slot; `SoaEnvelope::mailbox_owner` is the nominal ownership stamp on the envelope. Neither the facet nor its `ColumnDescriptor.row_offset` is a mailbox-object address.  
Evidence: `LG:.claude/v3/soa_layout/le-contract.md:12-48,294-310,341-361`; `LG:crates/lance-graph-contract/src/soa_envelope.rs:86-117,151-201`.

**OBSERVED:** the original `SoaEnvelope` doctrine calls this an in-place backing-store descriptor, explicitly not a transmitted packet. Its views are `&self` borrows and cannot outlive the implementing owner. Its required `as_le_bytes` representation is one contiguous row-strided sequence of `row_stride * n_rows` bytes; `column_le(row, col)` carves inside one such row.  
Evidence: `LG:crates/lance-graph-contract/src/soa_envelope.rs:1-39,142-216`; historical introduction and correction commits `4d0774b6e9cbbe1e072c14b27b27b80a4d824ec2` and `edf0a9dfef12d27544dfcf383663bbc2497236a2`.

**OBSERVED + INFERRED:** `NodeRowPacket` lawfully supplies that contiguous representation for `&[NodeRow]`. Real `MailboxSoA<N>` instead owns independent arrays and boxed planes and implements no `SoaEnvelope` at the pin. The real-owner test at `mailbox_soa.rs:1484-1511` proves `identity_plane_at` reads the live content/topic/angle planes and returns `None` beyond `populated`; that is native resident column access, not a queued envelope. Therefore `NodeRowPacket` is not proof of zero-copy transport for those separate columns. Resident typed-column access can be zero-copy; a queued descriptor can be payload-copy-free; Arrow `FixedSizeBinary(512)` encoding can still copy into its physical buffers. Full canonical-row encoding directly from every separate `MailboxSoA` column is not implemented or assumed here, and no row materialization is proposed.  
Evidence: `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:1484-1511`.

### 8.3 #2160 proves checked in-place reads, not deferred persistence

**OBSERVED:** [lance-graph#2160](https://github.com/AdaWorldAPI/lance-graph/pull/2160) defines `borrow_all_at` for `identity[index]`-shaped reads. At the pin, its caller still supplies `&BindStore`, the source's own `&FrameStore`, `&source`, positions, and the frame under which they were resolved. It checks the bound route/mapping and current frame, returns source borrows without allocation, and hands the positions back in their original order with repeats. It neither stores a source nor creates an owned queued transport value.  
Evidence: `LG:crates/lance-graph-dt64/src/lane.rs:54-82,696-764,829-874,901-935`.

**OBSERVED:** `MailboxLanes` makes the lifetime constraint explicit. One `Published<'a>` is a shared owner borrow; each socket has its own `FrameStore` and process-wide socket number in `CoordSpace.coordinates`. Frames, bindings, selections, and lane addresses are valid only for that publication and are foreign to a later publication, even of the same mailbox. Nothing survives the borrow and nothing is replayable.  
Evidence: `LG:crates/lance-graph-mailbox-lanes/src/lib.rs:1-39,156-193,202-231,297-340`.

### 8.4 Operative disposition

**OBSERVED + INFERRED:** the original architecture is already one writer with fire-and-forget owner-paired casts. `cast_on_behalf` supplies the live owner identity; `BatchWriter<P>` stages descriptors and ordered intent without inspecting payload content; the intended sink drains eagerly, coalesces through live-state reads, and writes while thinking continues; the successful write is followed by the paired owner-side `try_advance_phase`. The later byte-only `CycleWriter` composition leaves this descriptor path unwired. That implementation deviation is the finding. It does not authorize or require `MailboxFleet`, a second writer, a replacement resolver, or a new ownership abstraction.

## 9. Publication and recovery remain separate

[durable-rs#13](https://github.com/AdaWorldAPI/durable-rs/pull/13) remains the publication/recovery context. Its strict expected-version CAS candidate reconciles at the head by data, strict-publishes on the frame's base version, and reconciles again on conflict; its local filesystem witnesses identify conditional manifest creation as the commit point, and route recovery restores/fast-forwards the clock before the first new claim. These are consumed #13 receipts, not executions by this transport leg.

CAS does not resolve a descriptor, supply an SoA owner, or encode separate columns. It stays at authoritative cycle-store publication, separate from transport. No production CAS wiring is approved or added here.

## 10. Evidence limits

- **UNVERIFIED at runtime:** no Rust test, benchmark, allocator trace, or Lance write was executed by this transport leg. All runtime claims above are source-level control/data-flow conclusions.
- **OBSERVED as historical records only:** the 64k freeze timings and background-writer latency figures in repository documents/commits were not reproduced and are not used as current measurements.
- **UNVERIFIED:** the exact internal arrow-rs memcpy implementation behind `FixedSizeBinaryBuilder::append_value`; the call boundary and owning builder are source-observed.
- **UNVERIFIED:** the descriptor-based live-state flush and its concurrency/lifetime behavior are not implemented at this pin and were not executed here. The one-writer fire-and-forget contract is established from source/design records; no new owner lookup or substitute architecture is introduced.
- **OBSERVED:** original receipts are untouched; this document adds evidence only and modifies neither `lance-graph` production code nor the reference fork.
