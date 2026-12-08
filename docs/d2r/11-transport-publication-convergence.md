# D2-R11 — shared durable-transport and publication convergence ledger

**Coordination:** EXO-555 / EXO-552  
**Source pin:** `AdaWorldAPI/lance-graph@719c575f50399711e9e563f89cc4a88a80eae560`  
**Status:** source-audited evidence only; no production change, no reference-fork change, no D3 approval  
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

4. **INFERRED — this is unfinished caller/sink migration, not evidence that descriptor transport failed a technical gate.** The history records the zero-copy ruling, repeated unwired-status audits, and later connection of DR/lane callers to the already-byte-based `CycleWriter`. No inspected source or commit records an experiment showing that descriptors could not preserve fire-and-forget. The real missing piece is an owner/source resolution invocation at flush, not a new persistence architecture.

5. **OBSERVED + INFERRED — #2160 borrows, canonical geometry, and sole SoA ownership provide necessary native facts, but are not sufficient native transport as currently composed.** They supply owner identity, checked lane addresses, zero-copy borrows, and durable widths. They do not currently give the background writer a live source/fleet resolver, and their borrows cannot simply be retained in the queued job. In addition, the documented `NodeRowPacket` is over contiguous `[NodeRow]`, whereas the real `MailboxSoA` explicitly owns separate SoA columns. The exact gap must not be hidden behind the phrase “zero-copy descriptor.”  
   Evidence: §§4–5 below.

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
| C5 | `FixedSizeBinaryBuilder::with_capacity(...,512)` and `payload.append_value(image_payload)` for each final image row | background Lance writer | **OBSERVED:** the Arrow schema is nullable `FixedSizeBinary(512)`; landing rows have null payloads and only final image rows append bytes. **INFERRED:** this is the physical Arrow encoding membrane and is the justified place to pay the current serializer's byte cost. It cannot justify C1–C4 upstream. The exact arrow-rs internal memcpy instruction was not separately audited here. `LG:crates/lance-graph/src/graph/cycle_sink.rs:102-146,485-587`. |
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
| Sole `MailboxSoA<N>` ownership and `cast_on_behalf` | The mailbox owns its columns; `cast_on_behalf` derives `on_behalf` from `self.mailbox_id()`, preserving owner pairing without putting an owner field in the DTO. `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:14-27,58-153,776-812`. | Ownership authority is not a flush-time source resolver. `CycleWriter` currently receives only its sink and queued owned jobs. |
| `BatchWriter<P>` and descriptor prior art | Generic payload staging is content-blind. Examples use `RowSpanDescriptor { row_lo,row_hi,cycle }`; tests use `DirtyRange { first_row,rows,cycle }`. Ownership rides the cast pairing. `LG:crates/lance-graph-planner/examples/blw_rows.rs:521-538,1085-1143`; `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:1817-1877`. | These are examples/tests. The supervisor drain accepts only `BatchWriter<Vec<u8>>`; the descriptor never reaches the durable sink. |
| `LaneBinding` / `LaneAddr` | Binding carries route, frame, scope, selection coordinate space, field references, and `(field,LaneAddr)` mappings, never values. It can be kept in a `MapTable`; `addr(field)` returns the resolved address. `LG:crates/lance-graph-dt64/src/lane.rs:28-43,255-278,390-420`. | `MapLog::advance_lanes` reduces this to `addr.lane: u16` plus caller-supplied `TileId` and borrowed values for immediate encoding. It does not submit the binding, coordinate space, source, or frame store to the writer. `LG:crates/lance-graph-dt64-lance/src/lib.rs:421-450,503-540`. |
| #2160 `borrow_all_at` | Validates the binding and current frame, returns borrowed lanes one at a time, and returns the original positions without allocation, preserving order/repeats. `LG:crates/lance-graph-dt64/src/lane.rs:829-874,901-935`. | The returned `PresentLanes` borrows both the binding and source. It is not an owned, `'static` queued transport value. It proves native access while the source borrow is valid, not asynchronous resolution after the call returns. |
| `MailboxLanes` | Lends real `MailboxSoA` columns through `LaneRef` without copying. `LG:crates/lance-graph-mailbox-lanes/src/lib.rs:159-173,297-334`. | Each socket has a unique `coordinates` identity; addresses from another publication/socket are refused. A descriptor cannot assume that a bare lane number remains resolvable after that socket is gone. `LG:crates/lance-graph-mailbox-lanes/src/lib.rs:156-185,223-231,320-323`. |
| Canonical `NodeRow` geometry | `NodeRow` is locked to `16|16|480 = 512` bytes; `NodeRowPacket` exposes a contiguous `&[NodeRow]` as LE bytes without allocation. `LG:crates/lance-graph-contract/src/canonical_node.rs:837-900,1800-1898`. | The real `MailboxSoA` explicitly stores separate SoA columns and says it is **not** a deprecated `Vec<NodeRow>`. No `SoaEnvelope` implementation for `MailboxSoA` exists at this pin. Canonical width alone therefore does not supply a borrowed contiguous packet from the real owner. `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:135-176`; `LG:crates/lance-graph-contract/src/soa_envelope.rs:170-216`. |
| DT64 512-byte cast geometry | A DR64 map tile or 64 `u64` lane values occupy 512 bytes; narrower 256-value lanes use two casts. This supplies durable chunk geometry. `LG:crates/lance-graph-dt64-lance/src/lib.rs:28-49,71-117`. | `CAST_BYTES == NODE_ROW_STRIDE == 512` does not make a lane chunk a canonical `NodeRow`. The two layouts and their transport descriptors must not be conflated. |

### Sufficiency answer

**INFERRED:** existing contracts already provide the owner identity, native addresses, checked borrow mechanism, and physical widths that a descriptor needs. They do **not** yet provide the complete native transport because the submitted form discards the source/binding context and the background writer has no lawful invocation back into the sole owner at flush.

**OBSERVED:** the borrowed packet itself is deliberately not `Clone`/`Copy`; its contract says a borrow must not escape its mailbox and that work elsewhere takes an address and resolves it against the corpus there. This supports address-based flush resolution and rules out merely stuffing `NodeRowPacket<'a>` or `PresentLanes<'_, '_>` into the Tokio queue.  
Evidence: `LG:crates/lance-graph-contract/src/canonical_node.rs:1812-1833`.

## 5. Exact missing invocation points

The following are observed code boundaries, not a proposal for a replacement architecture:

1. **Descriptor erasure at the supervisor adapter.** `collect_casts(writer: &mut BatchWriter<Vec<u8>>, ...)` constructs concrete `SweepSlot { payload: Vec<u8> }`. Generic descriptors stop here.  
   `LG:crates/lance-graph-supervisor/src/cycle_driver.rs:337-393`.

2. **Concrete owned payload throughout seal/freeze.** `SweepSlot.payload`, `DetachedCycleBatch.landings`, and `DetachedCycleBatch.image` all require owned bytes. `persist_cycle` tests payload emptiness, freezes owned artifacts, and passes the owned batch to `WalSink`.  
   `LG:crates/lance-graph-planner/src/persist_sink.rs:165-194,345-390,580-633`.

3. **No owner/source resolver in background seal.** `seal_cycle` takes `&mut S`, `CycleFrame`, and `Vec<SweepSlot>`; it has no fleet, `LaneSource`, `LaneBinding`, `FrameStore`, or resolution callback. `CycleWriter::run` calls it with only `&mut self.sink`, the frame, and `job.casts`.  
   `LG:crates/lance-graph-supervisor/src/cycle_driver.rs:434-460`; `LG:crates/lance-graph-supervisor/src/cycle_writer.rs:300-347`.

4. **No live real-owner envelope at the Lance membrane.** At the pin, the only non-test production `SoaEnvelope` implementation found is `NodeRowPacket<'a>` over `[NodeRow]`; `MailboxSoA` has none. `NodeRowPacket::new` has other callers (including contract OCR and the deprecated symbiont bridge), but no cycle-writer caller reaches it.  
   `LG:crates/lance-graph-contract/src/canonical_node.rs:1800-1898`; `LG:crates/lance-graph-contract/src/ocr.rs:218`; `LG:crates/cognitive-shader-driver/src/mailbox_soa.rs:135-176`; `LG:docs/lotus/SEAL-FINALIZATION-MAP.md:149-155`.

**Exact missing contract (INFERRED):** at the existing flush seam, the writer must be able to resolve the descriptor against the same sole owner's current native source under the correct frame/coordinate space and obtain a borrow there. The current signatures provide no such invocation. This is the missing transport evidence. It is not evidence for a snapshot, frozen row generation, second owner, new writer, or new persistence carrier.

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

No B3, writer-topology, reconciliation, or restart-overlap conclusion from D2-R10 is changed by this ledger.

## 7. Shared handoff and convergence conditions

### For CC (EXO-555)

The shared finding is the exact unwired path in §5. The next implementation discussion can start from existing owner/address contracts and the existing cycle sink; it does not need another architecture or another relational investigation. D3 production implementation remains unapproved here.

### For Flow (relational commutation)

This leg consumed the supplied byte-chain handoff and did not reopen relational composition. Native transport findings are compatible with address correspondence: lane addresses and borrows already exist independently of tuple materialization. Nothing here requires a tuple carrier, global-ID round trip, or Cube-owned persistence columns.

### PROPOSED evidence gates, not implementation authorization

A future minimal transport witness should be judged against the existing documented contract, with the cycle-store semantics held constant:

1. A descriptor/address reaches the existing flush seam without C1/C2 eager payload materialization.
2. Resolution occurs against the real sole SoA owner under the valid frame/coordinate space; stale, foreign, or vanished resolution fails closed rather than reading a same-numbered lane from another source.
3. Freeze/coalescing selects descriptors/registers without C4 payload cloning; no snapshot isolation or frozen generation is introduced.
4. The single flush dereference feeds the existing Arrow membrane. Any digest change remains a separately reviewed cycle-store identity decision, not silently bundled with transport.
5. Existing `(cycle,batch_hash)` reconciliation, `SealTicket`, durable-prefix, failure-poisoning, and restore behavior remain unchanged unless separately authorized.
6. Normal fire-and-forget performs no Lance payload readback; restore-only R1 remains outside the resident hot path.

These gates restate the repository's existing zero-copy doctrine and the obligations exposed by this audit. They are not a competing design and were not executed in this leg.

## 8. Evidence limits

- **UNVERIFIED at runtime:** no Rust test, benchmark, allocator trace, or Lance write was executed by this transport leg. All runtime claims above are source-level control/data-flow conclusions.
- **OBSERVED as historical records only:** the 64k freeze timings and background-writer latency figures in repository documents/commits were not reproduced and are not used as current measurements.
- **UNVERIFIED:** the exact internal arrow-rs memcpy implementation behind `FixedSizeBinaryBuilder::append_value`; the call boundary and owning builder are source-observed.
- **UNVERIFIED:** a safe, production-quality flush resolver and its concurrency/lifetime behavior do not exist at this pin and were not designed or tested here.
- **OBSERVED:** original receipts are untouched; this document adds evidence only and modifies neither `lance-graph` production code nor the reference fork.
