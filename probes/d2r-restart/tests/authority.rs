//! D2-R10 §3: commit authority and stale-writer fencing.
//!
//! Every worker runs as its own OS process, spawned from this test binary
//! with an `#[ignore]`d phase entry point; supervisors synchronise with them
//! through a printed `@@HOLD=…@@` line and a line written to their stdin.
//! No sleep places a fault.
//!
//! The candidate under test is a rule that adds no state and no protocol:
//! **a frame is authoritative iff Lance published it at exactly
//! `base_version + 1` (its commit was not rebased over another writer's
//! commit) and no earlier such frame exists for its cycle.** Lance gives each version number to exactly one commit;
//! every frame already records its base. The rule is evaluated by a separate
//! reader process (`phase_authority`) over Lance's own version history,
//! never by the writer that produced the frame.
//!
//! Each test prints what the existing writer reported (`WAL=`) and what the
//! reader derives (`AUTH=`), and pins both, so the two can be compared.

use std::collections::BTreeMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use arrow_array::{RecordBatch, UInt64Array};
use futures::TryStreamExt;
use lance_graph::graph::cycle_sink::LanceCycleWriter;
use lance_graph_contract::scheduler::DatasetVersion;
use lance_graph_planner::persist_sink::{
    CommitError, CommitOutcome, CycleFrame, CycleId, DetachedCycleBatch, SweepSlot, WalSink,
};

const OWNER: u32 = 42;
const KIND_FRAME: u8 = 0; // cycle_sink.rs:104
const KIND_LANDING: u8 = 1; // cycle_sink.rs:107

fn emit(tag: &str, body: &str) {
    println!("@@{tag}={body}@@");
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn casts(cycle: u64, fill: u8) -> Vec<SweepSlot> {
    (0..2)
        .map(|i| SweepSlot {
            cycle: CycleId(cycle),
            stream_position: cycle * 100 + i,
            owner: OWNER,
            row: i,
            paired_move: None,
            payload: vec![fill; 512],
        })
        .collect()
}

fn frozen(cycle: u64, base: u64, fill: u8) -> DetachedCycleBatch {
    DetachedCycleBatch::freeze(
        CycleFrame::new(CycleId(cycle), DatasetVersion(base)),
        casts(cycle, fill),
    )
}

fn outcome(r: &Result<CommitOutcome, CommitError>) -> String {
    match r {
        Ok(CommitOutcome::Committed { version, cycle, .. }) => {
            format!("Committed(v{},c{})", version.0, cycle.0)
        }
        Ok(CommitOutcome::Reconciled {
            current_head,
            cycle,
            ..
        }) => format!("Reconciled(head{},c{})", current_head.0, cycle.0),
        Ok(CommitOutcome::NoChange { head }) => format!("NoChange(head{})", head.0),
        Err(CommitError::HashConflict { cycle, .. }) => format!("HashConflict(c{})", cycle.0),
        Err(CommitError::Fenced { current_head }) => format!("Fenced(head{})", current_head.0),
        Err(e) => format!("Err({e})").chars().take(80).collect(),
    }
}

/// A worker. `D2R_PLAN` is a comma list of `cycle:fill[:base]` offers. An
/// offer without a base is frozen on the head this process saw at open (so
/// a worker that was overtaken offers stale frames), or on the current head
/// when `D2R_FRESH` is set (a live owner). `D2R_HOLD=open` holds after open; `D2R_HOLD=after`
/// holds after the last commit (to be killed there).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point"]
async fn phase_worker() {
    let mut w = LanceCycleWriter::open(env("D2R_DATASET").unwrap())
        .await
        .unwrap();
    let base = w.head().0;
    let hold = || {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).unwrap();
    };
    if env("D2R_HOLD").as_deref() == Some("open") {
        emit("HOLD", &format!("open-at-{base}"));
        hold();
    }
    let mut out = Vec::new();
    for offer in env("D2R_PLAN").unwrap().split(',') {
        let mut it = offer.split(':');
        let (c, f) = (it.next().unwrap(), it.next().unwrap());
        let on = match it.next() {
            Some(b) => b.parse().unwrap(),
            None if env("D2R_FRESH").is_some() => w.head().0,
            None => base,
        };
        let r = w
            .commit_cycle(frozen(
                c.parse().unwrap(),
                on,
                u8::from_str_radix(f, 16).unwrap(),
            ))
            .await;
        out.push(format!("c{c}:{}", outcome(&r)));
    }
    emit("WAL", &out.join(","));
    if env("D2R_HOLD").as_deref() == Some("after") {
        emit("HOLD", "after-commit");
        hold();
    }
}

async fn frames_at(ds: &lance::Dataset) -> Vec<(u64, u64, u64)> {
    let mut scan = ds.scan();
    scan.filter(&format!("kind = {KIND_FRAME}")).unwrap();
    scan.project(&["cycle", "base_version", "batch_hash"])
        .unwrap();
    let batches: Vec<RecordBatch> = scan
        .try_into_stream()
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    let col = |b: &RecordBatch, n: &str| -> UInt64Array {
        b.column_by_name(n)
            .unwrap()
            .as_any()
            .downcast_ref::<UInt64Array>()
            .unwrap()
            .clone()
    };
    let mut out = Vec::new();
    for b in &batches {
        let (c, base, h) = (
            col(b, "cycle"),
            col(b, "base_version"),
            col(b, "batch_hash"),
        );
        for i in 0..b.num_rows() {
            out.push((c.value(i), base.value(i), h.value(i)));
        }
    }
    out
}

async fn landing_rows(ds: &lance::Dataset, cycle: u64) -> usize {
    ds.count_rows(Some(format!("kind = {KIND_LANDING} AND cycle = {cycle}")))
        .await
        .unwrap()
}

/// The reader. Walks Lance's version history in a fresh process, finds the
/// version at which each frame first became visible, and applies the rule.
/// Prints every frame as `c{cycle}:{hash:08x}@v{landed}/b{base}:{A|N}` and,
/// for each cycle, how many landing rows the existing `scan_sealed` surface
/// would hand to `restore`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point"]
async fn phase_authority() {
    let path = env("D2R_DATASET").unwrap();
    let head = lance::Dataset::open(&path).await.unwrap();
    // A frame instance is new at version v when v holds more copies of its
    // (cycle, base, hash) than v-1 did: identical re-publications count.
    let mut prev: BTreeMap<(u64, u64, u64), usize> = BTreeMap::new();
    let mut frames = Vec::new();
    for v in head.versions().await.unwrap() {
        let ds = head.checkout_version(v.version).await.unwrap();
        let mut now: BTreeMap<(u64, u64, u64), usize> = BTreeMap::new();
        for (c, base, h) in frames_at(&ds).await {
            *now.entry((c, base, h)).or_default() += 1;
        }
        for (&(c, base, h), &n) in &now {
            for _ in prev.get(&(c, base, h)).copied().unwrap_or(0)..n {
                frames.push((c, h, v.version, base));
            }
        }
        prev = now;
    }
    let mut rows = BTreeMap::new();
    for &(c, ..) in &frames {
        rows.insert(c, landing_rows(&head, c).await);
    }
    // Authoritative = published at exactly base + 1 (not rebased over
    // another commit) AND the first such frame of its cycle in version order.
    let mut first = std::collections::BTreeSet::new();
    let auth: Vec<String> = frames
        .iter()
        .map(|&(c, h, landed, base)| {
            let a = if landed == base + 1 && first.insert(c) {
                "A"
            } else {
                "N"
            };
            format!("c{c}:{:08x}@v{landed}/b{base}:{a}", h >> 32)
        })
        .collect();
    let rows: Vec<String> = rows.iter().map(|(c, n)| format!("c{c}={n}")).collect();
    emit(
        "AUTH",
        &format!("{};rows:{}", auth.join(","), rows.join(",")),
    );
}

fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("r10")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cmd(phase: &str, dir: &Path, extra: &[(&str, &str)]) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args([
        "--ignored",
        "--exact",
        phase,
        "--nocapture",
        "--test-threads=1",
    ])
    .env("D2R_DATASET", dir.join("w.lance"))
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    for (k, v) in extra {
        c.env(k, v);
    }
    c
}

/// The frame list of an `AUTH=` line, without the row counts.
fn frames_of(auth: &str) -> Vec<&str> {
    auth.split(';').next().unwrap().split(',').collect()
}

fn mark(body: &str, tag: &str) -> String {
    body.split("@@")
        .find_map(|s| s.strip_prefix(&format!("{tag}=")))
        .unwrap_or("<none>")
        .to_string()
}

/// Runs a worker to completion.
fn run(dir: &Path, plan: &str) -> String {
    let out = cmd(
        "phase_worker",
        dir,
        &[("D2R_PLAN", plan), ("D2R_FRESH", "1")],
    )
    .stdin(Stdio::null())
    .output()
    .unwrap();
    let body = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{body}");
    mark(&body, "WAL")
}

fn authority(dir: &Path) -> String {
    let out = cmd("phase_authority", dir, &[])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let body = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{body}");
    mark(&body, "AUTH")
}

/// A worker held at a sync point. `release` lets it continue and collects
/// its output; `kill` SIGKILLs it where it is.
struct Held {
    child: Child,
    out: std::io::BufReader<std::process::ChildStdout>,
    seen: String,
}

fn held(dir: &Path, plan: &str, at: &str) -> Held {
    let mut child = cmd("phase_worker", dir, &[("D2R_PLAN", plan), ("D2R_HOLD", at)])
        .spawn()
        .unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut seen = String::new();
    loop {
        let mut line = String::new();
        assert!(
            out.read_line(&mut line).unwrap() > 0,
            "worker exited: {seen}"
        );
        seen.push_str(&line);
        if line.contains("@@HOLD=") {
            return Held { child, out, seen };
        }
    }
}

impl Held {
    /// Lets the worker continue, without waiting for it.
    fn go(&mut self) {
        writeln!(self.child.stdin.as_mut().unwrap(), "go").unwrap();
    }
    fn release(mut self) -> String {
        self.go();
        self.collect()
    }
    /// Waits for the worker and returns its report.
    fn collect(mut self) -> String {
        let mut rest = String::new();
        self.out.read_to_string(&mut rest).unwrap();
        assert!(self.child.wait().unwrap().success(), "{rest}");
        self.seen.push_str(&rest);
        mark(&self.seen, "WAL")
    }
    fn kill(mut self) -> String {
        self.child.kill().unwrap();
        let st = self.child.wait().unwrap();
        assert!(!st.success());
        mark(&self.seen, "WAL")
    }
}

/// Holds two writers after open (each has cached head 1), releases both,
/// then collects both, so their commits are in flight together.
fn race(dir: &Path, plan_a: &str, plan_b: &str) -> (String, String) {
    let mut a = held(dir, plan_a, "open");
    let mut b = held(dir, plan_b, "open");
    a.go();
    b.go();
    (a.collect(), b.collect())
}

const ROUNDS: usize = 8;

/// Asserts that a racing pair was both reported `Committed` at v2 and v3 (in
/// either order) and that the reader marks exactly the v2 frame of cycle 2
/// authoritative. Returns which worker got v2.
fn check_race(wa: &str, wb: &str, auth: &str) -> usize {
    let winner = match (wa, wb) {
        ("c2:Committed(v2,c2)", "c2:Committed(v3,c2)") => 0,
        ("c2:Committed(v3,c2)", "c2:Committed(v2,c2)") => 1,
        other => panic!("expected both Committed at v2 and v3: {other:?}"),
    };
    let c2: Vec<&str> = frames_of(auth)
        .into_iter()
        .filter(|f| f.starts_with("c2:"))
        .collect();
    assert_eq!(c2.len(), 2, "{auth}");
    assert!(
        c2[0].ends_with("@v2/b1:A") && c2[1].ends_with("@v3/b1:N"),
        "{auth}"
    );
    winner
}

fn seed(dir: &Path) {
    assert_eq!(run(dir, "1:11"), "c1:Committed(v1,c1)");
}

/// C1. Concurrent conflicting publication: two writers open on head 1 and
/// commit a different cycle 2 together, over several rounds. Both are
/// reported `Committed` by the writer; the reader marks exactly one
/// authoritative. Which writer wins varies; both orders are legal.
#[test]
fn c1_concurrent_conflicting_publication() {
    let mut wins = [0usize; 2];
    for round in 0..ROUNDS {
        let dir = workdir(&format!("c1-{round}"));
        seed(&dir);
        let (wa, wb) = race(&dir, "2:22", "2:33");
        let auth = authority(&dir);
        println!("C1[{round}] A: {wa}  B: {wb}\nC1[{round}] reader: {auth}");
        wins[check_race(&wa, &wb, &auth)] += 1;
    }
    println!(
        "C1 winners over {ROUNDS} rounds: A={} B={}",
        wins[0], wins[1]
    );
}

/// C2. Stale worker after ownership transfer: A opens on head 1 and stalls;
/// B takes over and publishes cycles 2 and 3; A resumes and offers cycle 2
/// (taken) and cycle 4 (not taken by anyone). The writer accepts A's first
/// stale offer; the reader marks it non-authoritative.
#[test]
fn c2_stale_worker_after_ownership_transfer() {
    let dir = workdir("c2");
    seed(&dir);
    let a = held(&dir, "2:22,4:44", "open");
    let wb = run(&dir, "2:33,3:3a");
    let wa = a.release();
    let auth = authority(&dir);
    println!("C2 B: {wb}\nC2 A: {wa}\nC2 reader: {auth}");
    assert_eq!(wb, "c2:Committed(v2,c2),c3:Committed(v3,c3)");
    // The writer accepts A's first stale offer (rebased to v4), then its
    // cached head has moved and A's second offer is fenced by the WAL.
    assert_eq!(wa, "c2:Committed(v4,c2),c4:Fenced(head4)");
    let f = frames_of(&auth);
    assert_eq!(f.iter().filter(|x| x.ends_with(":A")).count(), 3, "{auth}");
    assert!(f.iter().any(|x| x.ends_with("@v4/b1:N")), "{auth}");
}

/// C3. Duplicate identical publication: two writers freeze the SAME batch
/// (same cycle, base and content, so the same hash) and commit together.
/// The writer does not reconcile the second (its fast path does not read),
/// so both land physically; exactly one copy is authoritative.
#[test]
fn c3_duplicate_identical_publication() {
    for round in 0..ROUNDS {
        let dir = workdir(&format!("c3-{round}"));
        seed(&dir);
        let (wa, wb) = race(&dir, "2:22", "2:22");
        let auth = authority(&dir);
        println!("C3[{round}] A: {wa}  B: {wb}\nC3[{round}] reader: {auth}");
        check_race(&wa, &wb, &auth);
        let c2: Vec<&str> = frames_of(&auth)
            .into_iter()
            .filter(|f| f.starts_with("c2:"))
            .collect();
        assert_eq!(c2[0].split('@').next(), c2[1].split('@').next());
    }
}

/// C4. Crash before publication: A is killed while held after open; B then
/// publishes cycle 2. Nothing of A's exists; B's frame is authoritative.
#[test]
fn c4_crash_before_publication() {
    let dir = workdir("c4");
    seed(&dir);
    let a = held(&dir, "2:22", "open");
    let wa = a.kill();
    let wb = run(&dir, "2:33");
    let auth = authority(&dir);
    println!("C4 A (killed): {wa}\nC4 B: {wb}\nC4 reader: {auth}");
    assert_eq!(wa, "<none>");
    assert_eq!(wb, "c2:Committed(v2,c2)");
    assert!(auth.contains("@v2/b1:A"), "{auth}");
    assert_eq!(auth.matches("c2:").count(), 1, "{auth}");
}

/// C5. Crash after publication: A publishes cycle 2 and is killed before
/// it can report anywhere. A restarted worker re-submits the same frozen
/// batch and reconciles; a different batch for cycle 2 is refused. A's
/// frame stays authoritative.
#[test]
fn c5_crash_after_publication() {
    let dir = workdir("c5");
    seed(&dir);
    let a = held(&dir, "2:22", "after");
    let wa = a.kill();
    // The restarted worker re-submits A's frozen batch: same cycle, content
    // and base (1). A real worker carries the frozen batch, not a re-freeze.
    let again = run(&dir, "2:22:1");
    let other = run(&dir, "2:33");
    let auth = authority(&dir);
    println!("C5 A (killed after commit): {wa}\nC5 re-submit: {again}\nC5 other: {other}\nC5 reader: {auth}");
    assert_eq!(wa, "c2:Committed(v2,c2)");
    assert!(auth.contains("@v2/b1:A"), "{auth}");
    assert_eq!(again, "c2:Reconciled(head2,c2)");
    assert!(other.contains("HashConflict(c2)"), "{other}");
}

/// C6. Recovery with physically present but non-authoritative data: after
/// C1's race, the surface `restore` reads (`scan_sealed` landings for the
/// cycle) holds BOTH frames' rows. FAILS IF the existing read path already
/// excludes the non-authoritative frame.
#[test]
fn c6_non_authoritative_rows_reach_the_restore_surface() {
    let dir = workdir("c6");
    seed(&dir);
    race(&dir, "2:22", "2:33");
    let auth = authority(&dir);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let sealed = rt.block_on(async {
        let w = LanceCycleWriter::open(dir.join("w.lance").to_str().unwrap())
            .await
            .unwrap();
        w.scan_sealed(Some(CycleId(1)))
            .await
            .unwrap()
            .iter()
            .filter(|l| l.cycle.0 == 2)
            .count()
    });
    println!("C6 reader: {auth}\nC6 scan_sealed cycle-2 landings: {sealed}");
    assert!(auth.contains("rows:c1=2,c2=4"), "{auth}");
    assert_eq!(sealed, 4, "both writers' landings reach restore");
}

/// C7. Stale worker whose FIRST offer is a cycle nobody took. A opens on
/// head 1 and stalls; B publishes cycles 2 and 3; A offers cycle 4. No frame
/// for cycle 4 exists, so first-per-cycle cannot fence it; only the base + 1
/// half of the rule can. The writer accepts it (a fresh cycle above its
/// cached `committed_through`, on its cached head: the fast path, no read).
#[test]
fn c7_stale_worker_fresh_cycle_is_fenced_only_by_base_plus_one() {
    let dir = workdir("c7");
    seed(&dir);
    let a = held(&dir, "4:44", "open");
    let wb = run(&dir, "2:33,3:3a");
    let wa = a.release();
    let auth = authority(&dir);
    println!("C7 B: {wb}\nC7 A: {wa}\nC7 reader: {auth}");
    assert_eq!(wa, "c4:Committed(v4,c4)");
    let f = frames_of(&auth);
    let c4: Vec<&&str> = f.iter().filter(|x| x.starts_with("c4:")).collect();
    assert_eq!(c4.len(), 1, "{auth}");
    assert!(c4[0].ends_with("@v4/b1:N"), "{auth}");
}

/// Removes the listed Lance versions (manifests and transaction files).
async fn clean_versions(path: &Path, versions: Vec<u64>) -> u64 {
    let ds = lance::Dataset::open(path.to_str().unwrap()).await.unwrap();
    let policy = lance::dataset::cleanup::CleanupPolicyBuilder::default()
        .versions(versions)
        .unwrap()
        .build();
    ds.cleanup_with_policy(policy).await.unwrap().old_versions
}

/// C8. Retention destroys candidate 1's evidence. After a C1 race, version 2
/// is cleaned up (versions 1 and 3 kept). The reader can no longer see that
/// the winner landed at base + 1: both cycle-2 frames now first appear at v3
/// and both are non-authoritative, although the winner's rows are still
/// present. A GAP WITNESS: publication position lives in the version
/// history, so candidate 1 needs that history retained (or the position
/// recorded); A4's cleanup-safety holds only for the unfiltered restore.
#[test]
fn c8_version_cleanup_erases_publication_position() {
    let dir = workdir("c8");
    seed(&dir);
    let (wa, wb) = race(&dir, "2:22", "2:33");
    let before = authority(&dir);
    check_race(&wa, &wb, &before);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let removed = rt.block_on(clean_versions(&dir.join("w.lance"), vec![2]));
    let after = authority(&dir);
    println!("C8 before: {before}\nC8 removed {removed} version(s)\nC8 after:  {after}");
    assert_eq!(removed, 1);
    let c2: Vec<&str> = frames_of(&after)
        .into_iter()
        .filter(|f| f.starts_with("c2:"))
        .collect();
    assert_eq!(c2.len(), 2, "{after}");
    assert!(c2.iter().all(|f| f.ends_with("@v3/b1:N")), "{after}");
    assert!(after.contains("rows:c1=2,c2=4"), "{after}");
}

/// C9. The restored CONTENT after a race, not just the landing count. The
/// existing `scan_image` (cycle_sink.rs:1200-1235) scans every image row of
/// the cycle in physical order into one map keyed by row, so on a duplicate
/// row the later physical payload replaces the earlier one. Pins whose
/// payload `restore` would apply for cycle 2: the rebased, non-authoritative
/// frame's. A GAP WITNESS for W-2: filtering `scan_sealed` alone would not
/// change this; the image read must be filtered too.
#[test]
fn c9_restore_image_takes_the_non_authoritative_payload() {
    let fills = [0x22u8, 0x33u8];
    for round in 0..ROUNDS {
        let dir = workdir(&format!("c9-{round}"));
        seed(&dir);
        let (wa, wb) = race(&dir, "2:22", "2:33");
        let auth = authority(&dir);
        let winner = check_race(&wa, &wb, &auth);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let image = rt.block_on(async {
            let w = LanceCycleWriter::open(dir.join("w.lance").to_str().unwrap())
                .await
                .unwrap();
            w.scan_image(CycleId(2)).await.unwrap()
        });
        let got: Vec<u8> = image.values().map(|p| p[0]).collect();
        println!(
            "C9[{round}] authoritative fill {:02x}, image fills {got:02x?}",
            fills[winner]
        );
        assert_eq!(image.len(), 2, "two rows");
        assert!(
            got.iter().all(|&f| f == fills[1 - winner]),
            "image is the loser's payload"
        );
    }
}

/// C10. Reconciliation after C7 is captured by the non-authoritative frame.
/// The existing `find_frame` (cycle_sink.rs:591-627) returns the first frame
/// row of the cycle without checking base or publication position. After
/// C7, no authoritative cycle-4 frame exists, yet a fresh writer offering
/// cycle 4 reconciles against A's stale frame (same batch) or is refused
/// with a hash conflict (different batch). A GAP WITNESS for W-1/W-3/W-4.
#[test]
fn c10_reconciliation_is_captured_by_a_stale_fresh_id_frame() {
    let dir = workdir("c10");
    seed(&dir);
    let a = held(&dir, "4:44", "open");
    run(&dir, "2:33,3:3a");
    assert_eq!(a.release(), "c4:Committed(v4,c4)");
    let same = run(&dir, "4:44:1");
    let other = run(&dir, "4:55");
    let auth = authority(&dir);
    println!("C10 same batch: {same}\nC10 other batch: {other}\nC10 reader: {auth}");
    let c4: Vec<&str> = frames_of(&auth)
        .into_iter()
        .filter(|f| f.starts_with("c4:"))
        .collect();
    assert_eq!(c4.len(), 1, "no new cycle-4 frame landed: {auth}");
    assert!(c4[0].ends_with(":N"), "{auth}");
    assert!(same.starts_with("c4:Reconciled("), "{same}");
    assert!(other.contains("HashConflict(c4)"), "{other}");
}
