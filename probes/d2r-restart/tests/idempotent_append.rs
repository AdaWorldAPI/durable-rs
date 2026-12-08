//! D2-R10 §3, candidate 2: Lance's own append idempotency as the commit-point
//! fence for a logical cycle id.
//!
//! `CommitBuilder::with_append_idempotency_property(p)` (lance-table-runtime
//! 15.0.0 `commit/builder.rs:375-400`): an Append carrying transaction
//! property `p = value` is refused with `append_already_committed(v)`, and
//! publishes nothing, if an Append with the same value committed after the
//! submission's `read_version`. The check reads the transaction history from
//! storage (`commit/transaction.rs:413-418`) and refuses when that history
//! has a gap (`:449-455`).
//!
//! This file drives the primitive directly, from separate OS processes,
//! against a probe dataset with a frame-like schema `(cycle, base, fill)`.
//! It does NOT go through `LanceCycleWriter`, which does not use the option:
//! these are witnesses for what the primitive gives, not for the writer.

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use arrow_array::{RecordBatch, UInt64Array, UInt8Array};
use arrow_schema::{DataType, Field, Schema};
use futures::TryStreamExt;
use lance::dataset::cleanup::CleanupPolicyBuilder;
use lance::dataset::{CommitBuilder, InsertBuilder, WriteMode, WriteParams};
use lance::Dataset;

const KEY: &str = "cycle";

fn emit(tag: &str, body: &str) {
    println!("@@{tag}={body}@@");
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("cycle", DataType::UInt64, false),
        Field::new("base", DataType::UInt64, false),
        Field::new("fill", DataType::UInt8, false),
    ]))
}

fn batch(cycle: u64, base: u64, fill: u8) -> RecordBatch {
    RecordBatch::try_new(
        schema(),
        vec![
            Arc::new(UInt64Array::from(vec![cycle; 2])),
            Arc::new(UInt64Array::from(vec![base; 2])),
            Arc::new(UInt8Array::from(vec![fill; 2])),
        ],
    )
    .unwrap()
}

/// One idempotent append of cycle `c` with `fill`, from the dataset as of
/// `read` (the pinned origin version). Returns `Ok(v)`, `Dup(v)` or `Err(..)`.
/// With `hold_staged`, the fragments are written and the transaction is
/// staged before the worker blocks, so a released pair commits concurrently.
async fn offer(path: &str, read: u64, c: u64, fill: u8, hold_staged: bool) -> String {
    let ds = Dataset::open(path)
        .await
        .unwrap()
        .checkout_version(read)
        .await
        .unwrap();
    let ds = Arc::new(ds);
    let txn = InsertBuilder::new(ds.clone())
        .with_params(&WriteParams {
            mode: WriteMode::Append,
            transaction_properties: Some(Arc::new(HashMap::from([(
                KEY.to_string(),
                format!("c{c}"),
            )]))),
            ..Default::default()
        })
        .execute_uncommitted(vec![batch(c, read, fill)])
        .await
        .unwrap();
    if hold_staged {
        emit("HOLD", "staged");
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).unwrap();
    }
    match CommitBuilder::new(ds)
        .with_append_idempotency_property(KEY)
        .execute(txn)
        .await
    {
        Ok(d) => format!("Ok(v{})", d.version().version),
        Err(e) => match e.append_already_committed_version() {
            Some(v) => format!("Dup(v{v})"),
            None => format!(
                "Err({})",
                e.to_string().chars().take(70).collect::<String>()
            ),
        },
    }
}

/// A worker. `D2R_PLAN` is a comma list of `cycle:fill` offers, all made
/// from read version `D2R_READ`. `D2R_HOLD=open` holds before the dataset
/// is opened; `staged` holds after the first offer is staged and before it
/// commits; `after` holds after the last commit (to be killed there).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point"]
async fn phase_idem() {
    let path = env("D2R_DATASET").unwrap();
    let read: u64 = env("D2R_READ").unwrap().parse().unwrap();
    let hold = || {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).unwrap();
    };
    if env("D2R_HOLD").as_deref() == Some("open") {
        emit("HOLD", "open");
        hold();
    }
    let mut out = Vec::new();
    let mut staged = env("D2R_HOLD").as_deref() == Some("staged");
    for o in env("D2R_PLAN").unwrap().split(',') {
        let (c, f) = o.split_once(':').unwrap();
        let r = offer(
            &path,
            read,
            c.parse().unwrap(),
            u8::from_str_radix(f, 16).unwrap(),
            std::mem::take(&mut staged),
        )
        .await;
        out.push(format!("c{c}:{r}"));
    }
    emit("WAL", &out.join(","));
    if env("D2R_HOLD").as_deref() == Some("after") {
        emit("HOLD", "after");
        hold();
    }
}

/// Seeds version 1 (cycle 1), or, with `D2R_CLEAN`, removes the listed
/// versions' manifests and transaction files (a retention action).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point"]
async fn phase_admin() {
    let path = env("D2R_DATASET").unwrap();
    if let Some(versions) = env("D2R_CLEAN") {
        let ds = Dataset::open(&path).await.unwrap();
        let vs = versions.split(',').map(|v| v.parse().unwrap()).collect();
        let policy = CleanupPolicyBuilder::default()
            .versions(vs)
            .unwrap()
            .build();
        let stats = ds.cleanup_with_policy(policy).await.unwrap();
        emit("ADMIN", &format!("removed_versions={}", stats.old_versions));
    } else {
        InsertBuilder::new(path.as_str())
            .execute(vec![batch(1, 0, 0x11)])
            .await
            .unwrap();
        emit("ADMIN", "seeded");
    }
}

/// Reports, per version, the cycle and fill rows it added: who is visible.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point"]
async fn phase_read() {
    let ds = Dataset::open(&env("D2R_DATASET").unwrap()).await.unwrap();
    let batches: Vec<RecordBatch> = ds
        .scan()
        .try_into_stream()
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    let mut rows = Vec::new();
    for b in &batches {
        let c = b.column(0).as_any().downcast_ref::<UInt64Array>().unwrap();
        let base = b.column(1).as_any().downcast_ref::<UInt64Array>().unwrap();
        let f = b.column(2).as_any().downcast_ref::<UInt8Array>().unwrap();
        for i in (0..b.num_rows()).step_by(2) {
            rows.push(format!(
                "c{}/b{}/{:02x}",
                c.value(i),
                base.value(i),
                f.value(i)
            ));
        }
    }
    emit(
        "READ",
        &format!("head=v{};{}", ds.version().version, rows.join(",")),
    );
}

fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("r10i")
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
    .env("D2R_DATASET", dir.join("i.lance"))
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    for (k, v) in extra {
        c.env(k, v);
    }
    c
}

fn mark(body: &str, tag: &str) -> String {
    body.split("@@")
        .find_map(|s| s.strip_prefix(&format!("{tag}=")))
        .unwrap_or("<none>")
        .to_string()
}

fn once(dir: &Path, phase: &str, tag: &str, extra: &[(&str, &str)]) -> String {
    let out = cmd(phase, dir, extra)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let body = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{body}");
    mark(&body, tag)
}

fn run(dir: &Path, read: &str, plan: &str) -> String {
    once(
        dir,
        "phase_idem",
        "WAL",
        &[("D2R_READ", read), ("D2R_PLAN", plan)],
    )
}

fn read(dir: &Path) -> String {
    once(dir, "phase_read", "READ", &[])
}

struct Held {
    child: Child,
    out: std::io::BufReader<std::process::ChildStdout>,
    seen: String,
}

fn held(dir: &Path, read: &str, plan: &str, at: &str) -> Held {
    let mut child = cmd(
        "phase_idem",
        dir,
        &[("D2R_READ", read), ("D2R_PLAN", plan), ("D2R_HOLD", at)],
    )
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
        assert!(!self.child.wait().unwrap().success());
        mark(&self.seen, "WAL")
    }
}

/// Holds two workers after staging, releases both, then collects both, so
/// their commits are in flight together.
fn race(dir: &Path, plan_a: &str, plan_b: &str) -> (String, String) {
    let mut a = held(dir, "1", plan_a, "staged");
    let mut b = held(dir, "1", plan_b, "staged");
    a.go();
    b.go();
    (a.collect(), b.collect())
}

const ROUNDS: usize = 8;

fn seed(dir: &Path) {
    assert_eq!(once(dir, "phase_admin", "ADMIN", &[]), "seeded");
}

/// I1. Concurrent conflicting publication: both workers stage a different
/// cycle 2 from read version 1, then commit together. Over several rounds:
/// exactly one publishes at v2, the other is refused with `Dup(v2)`, and only
/// the winner's rows exist. Which worker wins varies; both orders are legal.
#[test]
fn i1_concurrent_conflicting_publication() {
    let mut wins = [0usize; 2];
    for round in 0..ROUNDS {
        let dir = workdir(&format!("i1-{round}"));
        seed(&dir);
        let (wa, wb) = race(&dir, "2:22", "2:33");
        let r = read(&dir);
        println!("I1[{round}] A: {wa}  B: {wb}  store: {r}");
        let winner = match (wa.as_str(), wb.as_str()) {
            ("c2:Ok(v2)", "c2:Dup(v2)") => 0,
            ("c2:Dup(v2)", "c2:Ok(v2)") => 1,
            other => panic!("expected one Ok(v2) and one Dup(v2): {other:?}"),
        };
        wins[winner] += 1;
        let fill = ["22", "33"][winner];
        assert_eq!(r, format!("head=v2;c1/b0/11,c2/b1/{fill}"));
    }
    println!(
        "I1 winners over {ROUNDS} rounds: A={} B={}",
        wins[0], wins[1]
    );
}

/// I2. Stale worker after ownership transfer: A reads v1 and stalls; B
/// publishes cycles 2 and 3; A offers cycle 2 (taken) and cycle 4 (free).
/// FAILS IF the primitive fences a stale BASE: it does not. A's cycle 2 is
/// refused, A's cycle 4 is published on base 1 at v4.
#[test]
fn i2_stale_worker_after_ownership_transfer() {
    let dir = workdir("i2");
    seed(&dir);
    let a = held(&dir, "1", "2:22,4:44", "open");
    let b2 = run(&dir, "1", "2:33");
    let b3 = run(&dir, "2", "3:3a");
    let wa = a.release();
    let r = read(&dir);
    println!("I2 B: {b2} {b3}\nI2 A: {wa}\nI2 store: {r}");
    assert_eq!((b2.as_str(), b3.as_str()), ("c2:Ok(v2)", "c3:Ok(v3)"));
    assert_eq!(wa, "c2:Dup(v2),c4:Ok(v4)");
    assert!(r.ends_with("c4/b1/44"), "{r}");
}

/// I3. Duplicate identical publication, committed together: one publishes,
/// the copy is refused; no physical duplicate in any round.
#[test]
fn i3_duplicate_identical_publication() {
    for round in 0..ROUNDS {
        let dir = workdir(&format!("i3-{round}"));
        seed(&dir);
        let (wa, wb) = race(&dir, "2:22", "2:22");
        let r = read(&dir);
        println!("I3[{round}] A: {wa}  B: {wb}  store: {r}");
        let mut got = [wa, wb];
        got.sort();
        assert_eq!(got, ["c2:Dup(v2)".to_string(), "c2:Ok(v2)".to_string()]);
        assert_eq!(r, "head=v2;c1/b0/11,c2/b1/22");
    }
}

/// I4. Crash before publication: A killed while held; B publishes.
#[test]
fn i4_crash_before_publication() {
    let dir = workdir("i4");
    seed(&dir);
    let wa = held(&dir, "1", "2:22", "open").kill();
    let wb = run(&dir, "1", "2:33");
    let r = read(&dir);
    println!("I4 A (killed): {wa}\nI4 B: {wb}\nI4 store: {r}");
    assert_eq!((wa.as_str(), wb.as_str()), ("<none>", "c2:Ok(v2)"));
    assert_eq!(r, "head=v2;c1/b0/11,c2/b1/33");
}

/// I5. Crash after publication: A publishes and is killed; a restarted
/// worker re-submits from the same read version and learns the committed
/// version. A DIFFERENT payload under the same key is ALSO answered `Dup`:
/// first append wins even when content differs, so payload conflict is not
/// detected by the primitive and must be checked against the stored batch.
#[test]
fn i5_crash_after_publication() {
    let dir = workdir("i5");
    seed(&dir);
    let wa = held(&dir, "1", "2:22", "after").kill();
    let same = run(&dir, "1", "2:22");
    let other = run(&dir, "1", "2:33");
    let r = read(&dir);
    println!("I5 A (killed after): {wa}\nI5 same: {same}\nI5 other: {other}\nI5 store: {r}");
    assert_eq!(wa, "c2:Ok(v2)");
    assert_eq!(same, "c2:Dup(v2)");
    assert_eq!(other, "c2:Dup(v2)");
    assert_eq!(r, "head=v2;c1/b0/11,c2/b1/22");
}

/// I6. Retention interacting with an outstanding retry: after cycles 2 and 3
/// land, version 2's history is cleaned up; a retry of cycle 2 from its
/// original read version 1 can no longer prove it is a duplicate. FAILS IF
/// that retry publishes a second cycle 2. Records whether it is refused.
#[test]
fn i6_retry_across_a_retention_gap() {
    let dir = workdir("i6");
    seed(&dir);
    assert_eq!(run(&dir, "1", "2:22"), "c2:Ok(v2)");
    assert_eq!(run(&dir, "2", "3:3a"), "c3:Ok(v3)");
    let cleaned = once(&dir, "phase_admin", "ADMIN", &[("D2R_CLEAN", "2")]);
    let retry = once(
        &dir,
        "phase_idem",
        "WAL",
        &[("D2R_READ", "1"), ("D2R_PLAN", "2:22")],
    );
    let r = read(&dir);
    println!("I6 cleanup: {cleaned}\nI6 retry: {retry}\nI6 store: {r}");
    assert!(
        !retry.contains("Ok("),
        "a second cycle 2 was published: {retry}"
    );
    assert!(retry.starts_with("c2:Err(Commit conflict"), "{retry}");
    assert_eq!(r, "head=v3;c1/b0/11,c2/b1/22,c3/b2/3a");
}

/// I7. A retry must carry its ORIGINAL read version. The primitive checks
/// only appends committed after the submission's read version, so a
/// redelivery that re-reads the head and submits the same key from there
/// is not recognised. FAILS IF a same-key retry from a later read version is
/// refused: it is published again.
#[test]
fn i7_retry_from_a_later_read_version_is_not_deduplicated() {
    let dir = workdir("i7");
    seed(&dir);
    assert_eq!(run(&dir, "1", "2:22"), "c2:Ok(v2)");
    let retry = run(&dir, "2", "2:22");
    let r = read(&dir);
    println!("I7 retry from v2: {retry}\nI7 store: {r}");
    assert_eq!(retry, "c2:Ok(v3)");
    assert_eq!(r, "head=v3;c1/b0/11,c2/b1/22,c2/b2/22");
}
