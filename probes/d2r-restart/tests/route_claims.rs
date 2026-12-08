//! D2-R11 §4: route-version claims across a restart.
//!
//! `MapLog::advance_lanes` claims its route version from the clock
//! (`MapTable::claim`, a tick) before it submits the cycle; the cycle id IS
//! that version. A claimed version whose cycle never seals is a gap
//! (`dr.rs`, `MapTable::claim`). This file checks, across OS processes:
//!
//! - a version skipped by another holder of a shared clock (a gap the store
//!   never sees) restores;
//! - a claim abandoned by a kill (submitted, never sealed) leaves nothing, and
//!   the restored clock issues that same version again;
//! - restore fast-forwards the clock to the last stored cycle before the
//!   first new claim, which is the reconciliation that precedes a claim.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use lance_graph::graph::cycle_sink::LanceCycleWriter;
use lance_graph_dt64::dr::VersionClock;
use lance_graph_dt64_lance::{restore, LaneValues, MapLog, Settled};
use lance_graph_intake::{ShapeConfig, Table};
use lance_graph_supervisor::cycle_writer::cycle_writer;

const OWNER: u32 = 42;
const F_V: u8 = 1;

fn emit(tag: &str, body: &str) {
    println!("@@{tag}={body}@@");
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn hold(point: &str) {
    emit("HOLD", point);
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    panic!("expected to be killed at {point}");
}

fn owner() -> Table {
    let rows: Vec<Vec<Option<&str>>> = vec![vec![Some("K01"), Some("1")]];
    Table::from_rows(
        "rc",
        0x0303_0000,
        &["code", "v"],
        &rows,
        &ShapeConfig::default(),
    )
    .unwrap()
}

/// One cycle: lane `v`, tile 0, every row `fill`.
async fn advance(log: &mut MapLog, fill: u32, settle: bool) -> u64 {
    let t = owner();
    let binding = t.witness().binding.clone();
    let values = vec![fill; 64];
    let p = [u64::MAX];
    let v = log
        .advance_lanes(
            1,
            1,
            vec![],
            &binding,
            &[(F_V, 0, LaneValues::U32(&values), &p)],
        )
        .unwrap();
    if !settle {
        return v.0;
    }
    match log.settle_next().await {
        Some(Settled::Applied(x)) if x == v => v.0,
        other => panic!("did not seal: {other:?}"),
    }
}

/// `D2R_STEP`:
/// - `first`: genesis (v0); another holder of the shared clock takes v1;
///   an advance lands at v2.
/// - `abandon`: restores, claims the next version and submits it, then
///   holds before it seals (the supervisor kills).
/// - `next`: restores and lands one advance.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the q4 tests"]
async fn phase_claim() {
    let path = env("D2R_DATASET").unwrap();
    let step = env("D2R_STEP").unwrap();
    let sink = LanceCycleWriter::open(path).await.unwrap();
    let clock = VersionClock::new();
    let restored = if step == "first" {
        None
    } else {
        Some(restore(&sink, OWNER, clock.clone()).await.unwrap())
    };
    let before = restored.as_ref().map(|r| r.last.0).unwrap_or(0);
    let clock_at = clock.current().0;
    let head = sink.head();
    let (writer, handle) = cycle_writer(sink, head, 8);
    let (_exit, v) = tokio::join!(writer.run(), async {
        let mut log = match restored {
            None => {
                let mut log = MapLog::create(handle, OWNER, 1, 1, clock.clone()).unwrap();
                // Genesis seals with the first settle below; another holder
                // of the clock takes the next version and never lands it.
                let skipped = clock.tick().0;
                emit("SKIPPED", &skipped.to_string());
                let _ = log.settle_next().await;
                log
            }
            Some(r) => MapLog::resume(r, handle, OWNER),
        };
        if step == "abandon" {
            let v = advance(&mut log, 0xAB, false).await;
            emit("CLAIMED", &v.to_string());
            hold("claimed-unsealed");
        }
        advance(&mut log, if step == "first" { 3 } else { 4 }, true).await
    });
    emit(
        "CLAIM",
        &format!("restored_last={before};clock_after_restore={clock_at};landed={v}"),
    );
}

/// Restores in a fresh process and reports the last cycle and the cycles
/// the store holds.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the q4 tests"]
async fn phase_cycles() {
    let sink = LanceCycleWriter::open(env("D2R_DATASET").unwrap())
        .await
        .unwrap();
    let r = restore(&sink, OWNER, VersionClock::new()).await;
    emit(
        "CYCLES",
        &match r {
            Ok(r) => format!("last={};clock={}", r.last.0, r.table.current_version().0),
            Err(e) => format!("error={e:?}").chars().take(120).collect(),
        },
    );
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
    .env("D2R_DATASET", dir.join("q4.lance"));
    for (k, v) in extra {
        c.env(k, v);
    }
    c
}

fn mark(s: &str, tag: &str) -> String {
    let i = s
        .find(&format!("@@{tag}="))
        .unwrap_or_else(|| panic!("no {tag} in\n{s}"))
        + tag.len()
        + 3;
    s[i..i + s[i..].find("@@").unwrap()].to_string()
}

fn run(phase: &str, dir: &Path, extra: &[(&str, &str)]) -> String {
    let out = cmd(phase, dir, extra).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{phase}:\n{s}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    s
}

fn kill_at_hold(dir: &Path, extra: &[(&str, &str)]) -> String {
    use std::os::unix::process::ExitStatusExt;
    let mut child = cmd("phase_claim", dir, extra)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take();
    let out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut seen = String::new();
    for line in out.lines() {
        let line = line.unwrap();
        seen.push_str(&line);
        if line.contains("@@HOLD=") {
            break;
        }
    }
    child.kill().unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some(9));
    drop(stdin);
    seen
}

fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Q4. FAILS IF: a log with a skipped version (v1) does not restore; the
/// restored clock is not at the last stored cycle before the first new
/// claim; an abandoned claim (v3, submitted and killed before it sealed)
/// survives; or the next process does not issue and land v3.
#[test]
fn q4_skipped_and_abandoned_route_versions_are_gaps() {
    let dir = workdir("q4");
    let first = run("phase_claim", &dir, &[("D2R_STEP", "first")]);
    println!(
        "Q4 first: skipped={} {}",
        mark(&first, "SKIPPED"),
        mark(&first, "CLAIM")
    );
    assert_eq!(mark(&first, "SKIPPED"), "1");
    assert!(mark(&first, "CLAIM").ends_with("landed=2"));
    let after_first = mark(&run("phase_cycles", &dir, &[]), "CYCLES");
    println!("Q4 after first: {after_first}");
    assert_eq!(after_first, "last=2;clock=2");

    let killed = kill_at_hold(&dir, &[("D2R_STEP", "abandon")]);
    let claimed = mark(&killed, "CLAIMED");
    println!("Q4 abandoned claim: v{claimed}");
    assert_eq!(claimed, "3");
    let after_kill = mark(&run("phase_cycles", &dir, &[]), "CYCLES");
    println!("Q4 after kill: {after_kill}");
    assert_eq!(after_kill, "last=2;clock=2");

    let next = mark(&run("phase_claim", &dir, &[("D2R_STEP", "next")]), "CLAIM");
    println!("Q4 next: {next}");
    assert_eq!(next, "restored_last=2;clock_after_restore=2;landed=3");
    let end = mark(&run("phase_cycles", &dir, &[]), "CYCLES");
    println!("Q4 end: {end}");
    assert_eq!(end, "last=3;clock=3");
}
