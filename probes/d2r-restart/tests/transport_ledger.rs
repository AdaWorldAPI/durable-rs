//! D2-R11 §11: the byte ledger from owner-backed lane tiles to Lance.
//!
//! For each stage between a caller's lane tiles and the Lance write, this
//! measures the bytes allocated (a counting global allocator, enabled only
//! around the stage, on this thread) and the time, at three cycle sizes.
//! Physical storage encoding and I/O are timed apart from the resident
//! stages.
//!
//! Stages, in the order the existing composition runs them:
//!
//! | id | stage | code |
//! |----|-------|------|
//! | A  | `MapLog::advance_lanes` up to the submit (R0: `LaneValues::payloads`, casts, marker) | production, measured as is |
//! | B  | `Vec<SweepSlot>::clone` (R1, `seal_cycle`'s retry cache, `cycle_driver.rs:459`) | the same operation on same-shaped casts |
//! | C  | `DetachedCycleBatch::freeze` (R2 image clone + H hash) | production |
//! | D  | payload column through `FixedSizeBinaryBuilder::append_value` (R3, as `build_batch` does) | reproduced: `build_batch` is private |
//! | D' | payload column from one contiguous `Vec<u8>` by `Buffer::from_vec` | the alternative #2333 §7 step 2 names |
//! | E  | the whole seal through `LanceCycleWriter` (B, C, D, Lance encode, write, manifest) | production, timed from submit to `Settled::Applied` |
//! | F  | Lance append of the prebuilt `RecordBatch` alone (encode + write + manifest) | the I/O floor E contains |
//!
//! This measures bytes ALLOCATED, not bytes copied, storage size or
//! throughput (D2-R11 §10.5). Every payload-sized buffer here is filled by a
//! copy, but copies into existing buffers are not counted and a moving
//! `realloc` copies more than its counted growth.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::time::Instant;

use arrow_array::{FixedSizeBinaryArray, RecordBatch, RecordBatchIterator};
use lance::dataset::{WriteMode, WriteParams};
use lance::Dataset;
use lance_graph::graph::cycle_sink::{cycle_store_schema, LanceCycleWriter};
use lance_graph_contract::collapse_gate::MailboxId;
use lance_graph_contract::scheduler::DatasetVersion;
use lance_graph_dt64::dr::{TileId, VersionClock};
use lance_graph_dt64_lance::{LaneValues, MapLog, Settled};
use lance_graph_intake::{ShapeConfig, Table};
use lance_graph_planner::persist_sink::{CycleFrame, CycleId, DetachedCycleBatch, SweepSlot};
use lance_graph_supervisor::cycle_writer::cycle_writer;

// ── a counting allocator: bytes requested while this thread's switch is on ──

struct Counting;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static BYTES: Cell<u64> = const { Cell::new(0) };
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

fn note(n: usize) {
    // `try_with`: the allocator may run during thread-local teardown.
    let _ = ON.try_with(|on| {
        if on.get() {
            let _ = BYTES.try_with(|b| b.set(b.get() + n as u64));
            let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        }
    });
}

// SAFETY: every method forwards to `System` unchanged; the only addition is a
// thread-local counter update, which neither allocates nor touches the block.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: forwarded with the caller's layout, as `GlobalAlloc` requires.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was returned by `System` for `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size.saturating_sub(layout.size()));
        // SAFETY: `ptr`/`layout` came from `System`; forwarded unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Runs `f` with counting on; returns its result, bytes allocated,
/// allocation calls and microseconds.
fn measure<R>(f: impl FnOnce() -> R) -> (R, u64, u64, f64) {
    BYTES.with(|b| b.set(0));
    CALLS.with(|c| c.set(0));
    ON.with(|on| on.set(true));
    let t = Instant::now();
    let r = f();
    let us = t.elapsed().as_secs_f64() * 1e6;
    ON.with(|on| on.set(false));
    (r, BYTES.with(Cell::get), CALLS.with(Cell::get), us)
}

const OWNER: MailboxId = 42;
const F_V: u8 = 1;
const ROWS: usize = 256;
const CAST: usize = 512;

fn owner() -> Table {
    let rows: Vec<Vec<Option<&str>>> = vec![vec![Some("K01"), Some("1")]];
    Table::from_rows(
        "tl",
        0x0304_0000,
        &["code", "v"],
        &rows,
        &ShapeConfig::default(),
    )
    .unwrap()
}

/// `tiles` W256 `u32` lane tiles, 1 KiB each: the caller's owned lanes.
fn lanes(tiles: usize) -> Vec<Vec<u32>> {
    (0..tiles)
        .map(|t| {
            (0..ROWS as u32)
                .map(|i| i ^ (t as u32).wrapping_mul(2_654_435_761))
                .collect()
        })
        .collect()
}

/// The casts `MapLog` submits for these tiles, in its shape: one marker,
/// then per tile its value parts and one presence part, 512 bytes each.
fn casts_like(tiles: &[Vec<u32>]) -> Vec<SweepSlot> {
    let mut out = Vec::new();
    let mut pos = 0;
    let mut slot = |row: u64, payload: Vec<u8>| {
        out.push(SweepSlot {
            cycle: CycleId(1),
            stream_position: pos,
            owner: OWNER,
            row,
            paired_move: None,
            payload,
        });
        pos += 1;
    };
    slot(0, vec![0u8; CAST]);
    for (t, v) in tiles.iter().enumerate() {
        let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        for (part, c) in bytes.chunks(CAST).enumerate() {
            let mut p = vec![0u8; CAST];
            p[..c.len()].copy_from_slice(c);
            slot(((t as u64) << 8) | part as u64 | 1 << 40, p);
        }
        slot(((t as u64) << 8) | 7 | 1 << 40, vec![0xFFu8; CAST]);
    }
    out
}

struct Row {
    tiles: usize,
    lane_bytes: u64,
    stages: Vec<(&'static str, u64, u64, f64)>,
}

fn print(r: &Row) {
    println!(
        "LEDGER tiles={} lane_bytes={} casts={}",
        r.tiles,
        r.lane_bytes,
        1 + r.tiles * 3
    );
    for (id, bytes, calls, us) in &r.stages {
        println!(
            "LEDGER   {id:3} bytes={bytes:>10} x_lane={:>6.2} allocs={calls:>7} us={us:>10.1}",
            *bytes as f64 / r.lane_bytes as f64
        );
    }
}

/// Stages A–D' for one cycle of `tiles` tiles, on this thread.
async fn resident(tiles: usize, dir: &std::path::Path) -> Row {
    let data = lanes(tiles);
    let lane_bytes = (tiles * ROWS * 4) as u64;
    let mut stages = Vec::new();

    // A: production `advance_lanes`, the writer task never polled, so the
    // submit queues the casts and nothing else runs on any thread.
    let sink = LanceCycleWriter::open(dir.join("a.lance").to_str().unwrap())
        .await
        .unwrap();
    let head = sink.head();
    let (_writer, handle) = cycle_writer(sink, head, 4);
    let mut log = MapLog::create(handle, OWNER, 1, 1, VersionClock::new()).unwrap();
    let t = owner();
    let binding = t.witness().binding.clone();
    let p = [u64::MAX; ROWS / 64];
    let lane_tiles: Vec<(u8, TileId, LaneValues<'_>, &[u64])> = data
        .iter()
        .enumerate()
        .map(|(i, v)| (F_V, i as TileId, LaneValues::U32(v), &p[..]))
        .collect();
    let (v, bytes, calls, us) = measure(|| {
        log.advance_lanes(1, 1, vec![], &binding, &lane_tiles)
            .unwrap()
    });
    assert_eq!(v.0, 1);
    stages.push(("A", bytes, calls, us));

    // B: the retry clone.
    let casts = casts_like(&data);
    assert_eq!(casts.len(), 1 + tiles * 3);
    let (copy, bytes, calls, us) = measure(|| casts.clone());
    drop(copy);
    stages.push(("B", bytes, calls, us));

    // C: freeze (image clone + hash).
    let frame = CycleFrame::new(CycleId(1), DatasetVersion(1));
    let (batch, bytes, calls, us) = measure(|| DetachedCycleBatch::freeze(frame, casts));
    assert_eq!(batch.image.len(), 1 + tiles * 3);
    stages.push(("C", bytes, calls, us));

    // D: the payload column as `build_batch` builds it.
    let (col, bytes, calls, us) = measure(|| {
        let n = 1 + batch.landings.len() + batch.image.len();
        let mut b = arrow_array::builder::FixedSizeBinaryBuilder::with_capacity(n, CAST as i32);
        b.append_null();
        for _ in &batch.landings {
            b.append_null();
        }
        for payload in batch.image.values() {
            b.append_value(payload).unwrap();
        }
        b.finish()
    });
    stages.push(("D", bytes, calls, us));

    // D': one contiguous buffer becoming the column by move. Its one
    // allocation is the single transfer #2333 §7 step 2 keeps; the column
    // itself allocates no payload bytes.
    let (contig, bytes, calls, us) = measure(|| {
        let mut buf = Vec::with_capacity(batch.image.len() * CAST);
        for payload in batch.image.values() {
            buf.extend_from_slice(payload);
        }
        buf
    });
    stages.push(("D'1", bytes, calls, us));
    let (col2, bytes, calls, us) = measure(|| {
        FixedSizeBinaryArray::new(CAST as i32, arrow_buffer::Buffer::from_vec(contig), None)
    });
    stages.push(("D'2", bytes, calls, us));
    assert_eq!(col2.value(0), col.value(1), "same bytes either way");
    Row {
        tiles,
        lane_bytes,
        stages,
    }
}

/// E: one cycle through the production composition, timed from
/// `advance_lanes` to `Settled::Applied`; F: the Lance append of an
/// equivalent prebuilt batch.
async fn durable(tiles: usize, dir: &std::path::Path) -> (f64, f64) {
    let data = lanes(tiles);
    let sink = LanceCycleWriter::open(dir.join("e.lance").to_str().unwrap())
        .await
        .unwrap();
    let head = sink.head();
    let (writer, handle) = cycle_writer(sink, head, 4);
    let t = owner();
    let binding = t.witness().binding.clone();
    let p = [u64::MAX; ROWS / 64];
    let lane_tiles: Vec<(u8, TileId, LaneValues<'_>, &[u64])> = data
        .iter()
        .enumerate()
        .map(|(i, v)| (F_V, i as TileId, LaneValues::U32(v), &p[..]))
        .collect();
    let (_exit, e_us) = tokio::join!(writer.run(), async {
        let mut log = MapLog::create(handle, OWNER, 1, 1, VersionClock::new()).unwrap();
        let start = Instant::now();
        let v = log
            .advance_lanes(1, 1, vec![], &binding, &lane_tiles)
            .unwrap();
        match log.settle_next().await {
            Some(Settled::Applied(x)) if x == v => {}
            other => panic!("{other:?}"),
        }
        let us = start.elapsed().as_secs_f64() * 1e6;
        drop(log);
        us
    });

    // F: a RecordBatch of the same schema and row count, appended alone.
    let schema = cycle_store_schema();
    let n = 1 + 2 * (1 + tiles * 3);
    let cols: Vec<Arc<dyn arrow_array::Array>> = schema
        .fields()
        .iter()
        .map(|f| -> Arc<dyn arrow_array::Array> {
            use arrow_schema::DataType as T;
            match (f.is_nullable(), f.data_type()) {
                (true, dt) => arrow_array::new_null_array(dt, n),
                (false, T::UInt8) => Arc::new(arrow_array::UInt8Array::from(vec![0u8; n])),
                (false, T::UInt32) => Arc::new(arrow_array::UInt32Array::from(vec![0u32; n])),
                (false, T::UInt64) => Arc::new(arrow_array::UInt64Array::from(vec![0u64; n])),
                (false, dt) => panic!("unexpected non-nullable {dt:?}"),
            }
        })
        .collect();
    let mut cols = cols;
    let payload_at = schema.index_of("payload").unwrap();
    cols[payload_at] = Arc::new(FixedSizeBinaryArray::new(
        CAST as i32,
        arrow_buffer::Buffer::from_vec(vec![7u8; n * CAST]),
        None,
    ));
    let batch = RecordBatch::try_new(schema.clone(), cols).unwrap();
    let path = dir.join("f.lance");
    let seed = RecordBatch::new_empty(schema.clone());
    Dataset::write(
        RecordBatchIterator::new(vec![Ok(seed)], schema.clone()),
        path.to_str().unwrap(),
        None,
    )
    .await
    .unwrap();
    let start = Instant::now();
    Dataset::write(
        RecordBatchIterator::new(vec![Ok(batch)], schema),
        path.to_str().unwrap(),
        Some(WriteParams {
            mode: WriteMode::Append,
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    (e_us, start.elapsed().as_secs_f64() * 1e6)
}

fn workdir(name: &str) -> std::path::PathBuf {
    let d = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// T1. The ledger at 64, 1024 and 4096 tiles (64 KiB, 1 MiB, 4 MiB of lane
/// values). FAILS IF: the resident stages allocate less than one lane's
/// worth of payload bytes before Lance (the measurement would not be
/// measuring the copies), or the contiguous column allocates payload bytes
/// (D'2 must be a move).
#[tokio::test(flavor = "current_thread")]
async fn t1_byte_ledger_owner_to_lance() {
    for tiles in [64usize, 1024, 4096] {
        let dir = workdir(&format!("t1-{tiles}"));
        let mut row = resident(tiles, &dir).await;
        let (e_us, f_us) = durable(tiles, &dir).await;
        row.stages.push(("E", 0, 0, e_us));
        row.stages.push(("F", 0, 0, f_us));
        print(&row);
        let stage = |id: &str| row.stages.iter().find(|s| s.0 == id).unwrap().1;
        let before_lance = stage("A") + stage("B") + stage("C") + stage("D");
        assert!(before_lance >= row.lane_bytes, "the copies are visible");
        assert!(
            stage("D'2") < CAST as u64,
            "Buffer::from_vec copies nothing"
        );
    }
}
