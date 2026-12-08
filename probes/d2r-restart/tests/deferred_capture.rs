//! D2-R12 H2: a capture deferred past cycle v+1, through the existing writer
//! and restore.
//!
//! The question (EXO-552, handback `cb36e45e`; framing in review `e8f8f430`):
//! if the bytes published as cycle v are captured after the owner has already
//! made cycle v+1's change, what do the EXISTING `MapLog` / `LanceCycleWriter`
//! / `restore` do with them, can anything detect it, and which existing
//! invariant does it break? Nothing here adds a writer, resolver, generation
//! mechanism or snapshot: every arm uses the production surfaces as they are,
//! and only the moment the probe reads the owner's lane differs.
//!
//! The owner: tile 0, 64 positions. Every id keeps ONE value for the whole
//! run, `value(id) = id * 7 + 3`, so no value ever changes. Only the map
//! changes: v1 maps positions to ids 100..164, v2 reverses that order (a
//! reorder, which `TileLog` records as a new generation). The lane holds
//! `value(map[i])` at position i, so it is laid out by the map in force.
//!
//! Arms, one dataset each:
//! - EAGER: v1's lane is captured at v1 (`layout(M1)`), v2's at v2.
//! - DEFERRED: v1's lane is captured after the owner applied v2's reorder,
//!   i.e. `layout(M2)`, and published as v1 with v1's map M1.
//! - COALESCED: v1 publishes its map only; the lane change is published once,
//!   at v2 (the cycle whose state the capture actually reflects).

use std::collections::BTreeMap;
use std::path::PathBuf;

use lance_graph::graph::cycle_sink::LanceCycleWriter;
use lance_graph_dt64::dr::{LocalMap, RouteVersion, VersionClock, Width};
use lance_graph_dt64_lance::{restore, LaneValues, MapLog, OwnedLaneValues, Settled, LANE_ROW};
use lance_graph_intake::{ShapeConfig, Table};
use lance_graph_planner::persist_sink::{
    CommitError, CommitOutcome, CycleFrame, CycleId, DetachedCycleBatch, SweepSlot, WalSink,
};
use lance_graph_supervisor::cycle_writer::cycle_writer;

const OWNER: u32 = 42;
const F_V: u8 = 1;
const TILE: u32 = 0;
const N: usize = 64;

fn owner() -> Table {
    let rows: Vec<Vec<Option<&str>>> = vec![vec![Some("K01"), Some("1")]];
    Table::from_rows(
        "h2",
        0x0303_0000,
        &["code", "v"],
        &rows,
        &ShapeConfig::default(),
    )
    .unwrap()
}

fn value(id: u64) -> u32 {
    (id * 7 + 3) as u32
}

fn m1() -> Vec<u64> {
    (100..100 + N as u64).collect()
}

fn m2() -> Vec<u64> {
    m1().into_iter().rev().collect()
}

/// The lane as the owner holds it under `map`: position i holds `value(map[i])`.
fn layout(map: &[u64]) -> Vec<u32> {
    map.iter().map(|&id| value(id)).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Arm {
    Eager,
    Deferred,
    Coalesced,
}

fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Genesis (v0), then v1 and v2 as the arm captures them. Returns the lane
/// address the binding resolved for `F_V`.
async fn land(arm: Arm, path: &str) -> u16 {
    let sink = LanceCycleWriter::open(path).await.unwrap();
    let head = sink.head();
    let (writer, handle) = cycle_writer(sink, head, 8);
    let t = owner();
    let binding = t.witness().binding.clone();
    let lane = binding.addr(F_V).unwrap().lane;
    let p = [u64::MAX];
    let (_exit, ()) = tokio::join!(writer.run(), async {
        let mut log = MapLog::create(handle, OWNER, 1, 1, VersionClock::new()).unwrap();
        // Genesis carries no advance: it seals and settles to `None`; a failed
        // seal would settle to `Some(NotDurable | OutcomeUnknown)`.
        assert!(log.settle_next().await.is_none(), "genesis sealed");

        // The owner's lane after v1's change, and after v2's.
        let at_v1 = layout(&m1());
        let at_v2 = layout(&m2());
        // What v1 publishes: the eager capture, the deferred one, or nothing.
        let v1_lane: Option<&[u32]> = match arm {
            Arm::Eager => Some(&at_v1),
            Arm::Deferred => Some(&at_v2),
            Arm::Coalesced => None,
        };
        let map1 = LocalMap::prepare(Width::W64, &m1()).unwrap();
        let v1 = match v1_lane {
            Some(values) => log
                .advance_lanes(
                    1,
                    1,
                    vec![(TILE, Some(map1))],
                    &binding,
                    &[(F_V, TILE, LaneValues::U32(values), &p)],
                )
                .unwrap(),
            None => log.advance(1, 1, vec![(TILE, Some(map1))]).unwrap(),
        };
        assert_eq!(v1, RouteVersion(1));
        assert!(matches!(log.settle_next().await, Some(Settled::Applied(v)) if v == v1));

        let map2 = LocalMap::prepare(Width::W64, &m2()).unwrap();
        let v2 = log
            .advance_lanes(
                1,
                1,
                vec![(TILE, Some(map2))],
                &binding,
                &[(F_V, TILE, LaneValues::U32(&at_v2), &p)],
            )
            .unwrap();
        assert_eq!(v2, RouteVersion(2));
        assert!(matches!(log.settle_next().await, Some(Settled::Applied(v)) if v == v2));
    });
    lane
}

/// The lane values a single sealed cycle published for `(lane, TILE)`, or
/// `None` when that cycle landed no lane value.
fn lane_in(image: &BTreeMap<u64, Vec<u8>>, lane: u16) -> Option<Vec<u32>> {
    let row = LANE_ROW | (u64::from(lane) << 40) | (u64::from(TILE) << 3);
    image.get(&row).map(|p| {
        p[..N * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect()
    })
}

/// What a fresh reader sees of one arm.
#[derive(Debug)]
struct Seen {
    /// `restore` succeeded.
    restored: bool,
    /// The head lane tile `restore` returns.
    head_lane: Vec<u32>,
    /// Exact historical v1: positions whose published value does not belong to
    /// the id the v1 map puts there. `None`: v1 published no lane value.
    v1_wrong: Option<usize>,
    /// The same at v2.
    v2_wrong: Option<usize>,
}

async fn read(path: &str, lane: u16) -> Seen {
    let sink = LanceCycleWriter::open(path).await.unwrap();
    let r = restore(&sink, OWNER, VersionClock::new()).await;
    let Ok(r) = r else {
        return Seen {
            restored: false,
            head_lane: vec![],
            v1_wrong: None,
            v2_wrong: None,
        };
    };
    let head_lane = match &r.lanes[&(lane, TILE)].0 {
        OwnedLaneValues::U32(v) => v.clone(),
        other => panic!("{other:?}"),
    };
    let mut wrong = [None, None];
    for (k, v) in [1u64, 2].into_iter().enumerate() {
        let image = sink.scan_image(CycleId(v)).await.unwrap();
        let map = r.table.diagnose_at(RouteVersion(v), TILE).unwrap();
        wrong[k] = lane_in(&image, lane).map(|values| {
            (0..N)
                .filter(|&i| values[i] != value(map.global(i as u8).unwrap()))
                .count()
        });
    }
    Seen {
        restored: true,
        head_lane,
        v1_wrong: wrong[0],
        v2_wrong: wrong[1],
    }
}

/// H2-1. FAILS IF:
/// - any arm does not restore (the store would then DETECT the deferral);
/// - the arms disagree at the head (deferral would be visible to a head read);
/// - EAGER mislabels any position at v1 or v2;
/// - DEFERRED's v1 is not wrong at every one of the 64 moved positions;
/// - COALESCED's v1 claims a lane value (it must publish none) or its v2 is
///   wrong anywhere.
#[tokio::test(flavor = "multi_thread")]
async fn h2_1_deferred_capture_restores_silently_and_mislabels_v1() {
    let dir = workdir("h2-1");
    let mut seen = Vec::new();
    for arm in [Arm::Eager, Arm::Deferred, Arm::Coalesced] {
        let path = dir.join(format!("{arm:?}.lance"));
        let path = path.to_str().unwrap();
        let lane = land(arm, path).await;
        let s = read(path, lane).await;
        println!(
            "H2-1 {arm:?}: restored={} head_lane[0..3]={:?} v1_wrong={:?} v2_wrong={:?}",
            s.restored,
            &s.head_lane[..3.min(s.head_lane.len())],
            s.v1_wrong,
            s.v2_wrong
        );
        seen.push((arm, s));
    }
    for (arm, s) in &seen {
        assert!(s.restored, "{arm:?} restores");
        assert_eq!(s.head_lane, layout(&m2()), "{arm:?} head is the v2 lane");
        assert_eq!(s.v2_wrong, Some(0), "{arm:?} v2 is exact");
    }
    let by = |a: Arm| &seen.iter().find(|(x, _)| *x == a).unwrap().1;
    assert_eq!(by(Arm::Eager).v1_wrong, Some(0), "eager v1 is exact");
    assert_eq!(
        by(Arm::Deferred).v1_wrong,
        Some(N),
        "deferred v1 pairs v1's map with v2's layout"
    );
    assert_eq!(
        by(Arm::Coalesced).v1_wrong,
        None,
        "coalesced v1 publishes no lane value"
    );
}

// ── H2-2: a retry through one real `LanceCycleWriter` ──

fn cast(cycle: u64, pos: u64, row: u64, fill: u8) -> SweepSlot {
    SweepSlot {
        cycle: CycleId(cycle),
        stream_position: pos,
        owner: OWNER,
        row,
        paired_move: None,
        payload: vec![fill; 512],
    }
}

/// H2-2. One cycle's capture is committed. The acknowledgement is treated as
/// lost; the owner has mutated since. FAILS IF:
/// - re-submitting the RETAINED captured batch does not reconcile, or appends;
/// - re-submitting a capture RE-SAMPLED from the owner's later state is not
///   refused as a hash conflict (it would publish other bytes as the same
///   cycle), or changes the head;
/// - the store's image of the cycle is not the first capture afterwards.
#[tokio::test(flavor = "multi_thread")]
async fn h2_2_retry_uses_the_captured_bytes_not_the_live_state() {
    let dir = workdir("h2-2");
    let path = dir.join("r.lance");
    let mut sink = LanceCycleWriter::open(path.to_str().unwrap()).await.unwrap();
    let base = sink.head();
    let frame = CycleFrame::new(CycleId(1), base);
    let captured = DetachedCycleBatch::freeze(frame, vec![cast(1, 0, 5, 0xAA), cast(1, 1, 6, 0xAB)]);
    let retained = captured.clone();

    let first = sink.commit_cycle(captured).await.unwrap();
    let CommitOutcome::Committed { version, batch_hash, .. } = first else {
        panic!("{first:?}")
    };
    println!("H2-2 first: committed at {version:?} hash={batch_hash:#x}");

    // The owner kept going: the live rows now hold other bytes.
    let resampled = DetachedCycleBatch::freeze(frame, vec![cast(1, 0, 5, 0xCC), cast(1, 1, 6, 0xAB)]);

    let again = sink.commit_cycle(retained).await;
    println!("H2-2 retained retry: {again:?}");
    assert!(
        matches!(again, Ok(CommitOutcome::Reconciled { .. })),
        "the retained capture reconciles"
    );
    assert_eq!(sink.head(), version, "no second append");

    let live = sink.commit_cycle(resampled).await;
    println!("H2-2 re-sampled retry: {live:?}");
    assert!(
        matches!(live, Err(CommitError::HashConflict { stored_hash, .. }) if stored_hash == batch_hash),
        "a re-sampled capture is refused"
    );
    assert_eq!(sink.head(), version, "nothing written");

    let image = sink.scan_image(CycleId(1)).await.unwrap();
    assert_eq!(image[&5], vec![0xAA; 512], "the store holds the first capture");
}
