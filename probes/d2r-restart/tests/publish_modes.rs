//! D2-R11 §1–§2: publication modes for one logical cycle, compared under the
//! same two-process schedules.
//!
//! Every mode publishes the same frame-like batch `(cycle, base, fill)` into
//! a probe dataset, from separate OS processes. None goes through
//! `LanceCycleWriter`; these are witnesses for what each existing primitive
//! gives, not for the writer.
//!
//! | mode     | primitive (Lance 15.0.0) |
//! |----------|--------------------------|
//! | `strict` | `lance_table_runtime::commit::commit_transaction` with `CommitTransactionOptions::with_expected_latest_version(base)`: one attempt, manifest `base+1` or a conflict (`commit/transaction.rs:322-411`) |
//! | `cas`    | `strict`, preceded and (on conflict) followed by a reconciliation read of the cycle at the head. The candidate composition |
//! | `assert` | Transaction V2: `AddFragment` + `AddDataFile` + `AssertUniqueKeys` over `cycle`, committed with `CommitBuilder::with_experimental_composite_operations(true)` |
//! | `merge`  | `MergeInsertBuilder` on `cycle`, `WhenMatched::DoNothing` + `WhenNotMatched::InsertAll`, staged with `execute_uncommitted_batches` and committed with `CommitBuilder` (the stable strict-key path: `Operation::Update { inserted_rows_filter }`) |
//!
//! The batch's `base` is the version the worker read and froze its batch on;
//! `strict` and `cas` publish only onto that version.

use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use arrow_array::{RecordBatch, UInt64Array, UInt8Array};
use arrow_schema::{DataType, Field, Schema};
use futures::TryStreamExt;
use lance::dataset::cleanup::CleanupPolicyBuilder;
use lance::dataset::optimize::{compact_files, CompactionOptions};
use lance::dataset::transaction::{Operation, Transaction};
use lance::dataset::write::merge_insert::{MergeInsertBuilder, WhenMatched, WhenNotMatched};
use lance::dataset::{CommitBuilder, InsertBuilder, WriteMode, WriteParams};
use lance::Dataset;
use lance_table::format::key_existence::{FilterType, KeyExistenceFilter};
use lance_table::format::ManifestBuildConfig;
use lance_table::io::commit::CommitConfig;
use lance_table::transaction::action::{
    Action, AddDataFile, AddFragment, AssertUniqueKeys, CompositeOperation, FieldRef, Ref, UserStep,
};
use lance_table_runtime::commit::{commit_transaction, CommitHooks, CommitTransactionOptions};
use lance_table_runtime::Table;

fn emit(tag: &str, body: &str) {
    println!("@@{tag}={body}@@");
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        // `cycle` is declared the unenforced primary key: merge-insert builds
        // its inserted-key filter only for a declared key (`merge_insert.rs:495-507`).
        Field::new("cycle", DataType::UInt64, false).with_metadata(
            [(
                "lance-schema:unenforced-primary-key:position".to_string(),
                "0".to_string(),
            )]
            .into(),
        ),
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

fn hold() {
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).unwrap();
}

fn short(e: impl std::fmt::Display) -> String {
    let s = e.to_string();
    let kind = if s.contains("onflict") || s.contains("advanced") {
        "Conflict"
    } else {
        "Err"
    };
    format!("{kind}({})", s.chars().take(60).collect::<String>())
}

/// The cycle's batch at the head, as `(base, fill)`, if any.
async fn at_head(path: &str, c: u64) -> (u64, Option<(u64, u8)>) {
    let ds = Dataset::open(path).await.unwrap();
    let mut scan = ds.scan();
    scan.filter(&format!("cycle = {c}")).unwrap();
    let batches: Vec<RecordBatch> = scan
        .try_into_stream()
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    let found = batches.iter().find(|b| b.num_rows() > 0).map(|b| {
        let base = b.column(1).as_any().downcast_ref::<UInt64Array>().unwrap();
        let f = b.column(2).as_any().downcast_ref::<UInt8Array>().unwrap();
        (base.value(0), f.value(0))
    });
    (ds.version().version, found)
}

/// Reconciliation verdict against the head, or `None` if the cycle is absent.
async fn reconcile(path: &str, c: u64, base: u64, fill: u8) -> Option<String> {
    let (head, found) = at_head(path, c).await;
    found.map(|got| {
        if got == (base, fill) {
            format!("Reconciled(head{head})")
        } else {
            format!("HashConflict(head{head})")
        }
    })
}

async fn append_txn(ds: &Arc<Dataset>, c: u64, base: u64, fill: u8) -> Transaction {
    InsertBuilder::new(ds.clone())
        .with_params(&WriteParams {
            mode: WriteMode::Append,
            ..Default::default()
        })
        .execute_uncommitted(vec![batch(c, base, fill)])
        .await
        .unwrap()
}

/// Strict publication through the runtime: only onto `expected`.
async fn strict_commit(path: &str, txn: &Transaction, expected: u64) -> String {
    let (state, manifest, refs) = Table::open(path).await.unwrap().into_parts();
    let table = Table::from_parts(state.clone(), manifest, refs);
    let build = ManifestBuildConfig::default();
    let commit = CommitConfig::default();
    let options =
        CommitTransactionOptions::new(&build, &commit, state.manifest_location.naming_scheme)
            .with_expected_latest_version(expected);
    match commit_transaction(
        &table,
        &state.object_store,
        state.commit_handler.as_ref(),
        txn,
        options,
        CommitHooks {
            index: None,
            lifecycle: None,
        },
    )
    .await
    {
        Ok((m, _)) => format!("Ok(v{})", m.version),
        Err(e) => short(e),
    }
}

/// The same append, as Transaction V2 actions plus a key assertion.
fn composite(read: u64, appended: &Transaction, c: u64) -> Transaction {
    let Operation::Append { fragments } = &appended.operation else {
        panic!("expected an Append");
    };
    let mut actions = Vec::new();
    for (i, f) in fragments.iter().enumerate() {
        let local = Ref::Local(i as u32);
        actions.push(Action::AddFragment(AddFragment {
            id: local,
            physical_rows: f.physical_rows.unwrap() as u64,
            row_id_meta: None,
            last_updated_at_version_meta: None,
            created_at_version_meta: None,
            data_change: true,
        }));
        for file in &f.files {
            let field_ids = file
                .fields
                .iter()
                .map(|&id| FieldRef::Committed(id))
                .collect();
            let mut file = file.clone();
            file.fields = Arc::from(Vec::<i32>::new());
            actions.push(Action::AddDataFile(AddDataFile {
                fragment: local,
                file,
                field_ids,
                data_change: true,
                base: None,
            }));
        }
    }
    actions.push(Action::AssertUniqueKeys(AssertUniqueKeys {
        key_fields: vec![FieldRef::Committed(0)],
        filter: KeyExistenceFilter {
            field_ids: Vec::new(),
            filter: FilterType::ExactSet(HashSet::from([c])),
        },
    }));
    Transaction::new(
        read,
        Operation::CompositeOperation(CompositeOperation::new(vec![UserStep::new(
            format!("cycle {c}"),
            actions,
        )])),
        None,
    )
}

/// The frame's base version, checked out. `None` when retention removed it.
async fn base(path: &str, read: u64) -> Option<Arc<Dataset>> {
    let ds = Dataset::open(path).await.unwrap();
    ds.checkout_version(read).await.ok().map(Arc::new)
}

async fn offer(mode: &str, path: &str, read: u64, c: u64, fill: u8, staged: bool) -> String {
    // `cas` reconciles at the head first: its verdict for a cycle already
    // published needs no historical manifest, so it must not wait on the
    // base checkout (which retention may have removed).
    if mode == "cas" {
        if let Some(v) = reconcile(path, c, read, fill).await {
            return v;
        }
    }
    let Some(ds) = base(path, read).await else {
        // The base is gone, so the head has moved past it: no strict
        // publication onto it can succeed.
        return format!("BaseGone(base{read})");
    };
    let wait = || {
        if staged {
            emit("HOLD", "staged");
            hold();
        }
    };
    match mode {
        "strict" => {
            let txn = append_txn(&ds, c, read, fill).await;
            wait();
            strict_commit(path, &txn, read).await
        }
        "cas" => {
            let txn = append_txn(&ds, c, read, fill).await;
            wait();
            let r = strict_commit(path, &txn, read).await;
            if !r.starts_with("Conflict") {
                return r;
            }
            match reconcile(path, c, read, fill).await {
                Some(v) => v,
                None => format!("Fenced(base{read})"),
            }
        }
        "assert" => {
            let txn = composite(read, &append_txn(&ds, c, read, fill).await, c);
            wait();
            match CommitBuilder::new(ds)
                .with_experimental_composite_operations(true)
                .execute(txn)
                .await
            {
                Ok(d) => format!("Ok(v{})", d.version().version),
                Err(e) => short(e),
            }
        }
        "merge" => {
            let job = MergeInsertBuilder::try_new(ds.clone(), vec!["cycle".into()])
                .unwrap()
                .when_matched(WhenMatched::DoNothing)
                .when_not_matched(WhenNotMatched::InsertAll)
                .try_build()
                .unwrap();
            let u = job
                .execute_uncommitted_batches(vec![batch(c, read, fill)])
                .await
                .unwrap();
            let inserted = u.stats.num_inserted_rows;
            wait();
            match CommitBuilder::new(ds).execute(u.transaction).await {
                Ok(d) => format!("Ok(v{},+{inserted})", d.version().version),
                Err(e) => short(e),
            }
        }
        other => panic!("unknown mode {other}"),
    }
}

/// A worker. `D2R_PLAN` is a comma list of `cycle:fill` offers from read
/// version `D2R_READ` (`head` = the head at open). `D2R_HOLD=open|staged|after`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point"]
async fn phase_pub() {
    let path = env("D2R_DATASET").unwrap();
    let mode = env("D2R_MODE").unwrap();
    let read: u64 = match env("D2R_READ").as_deref() {
        Some("head") | None => Dataset::open(&path).await.unwrap().version().version,
        Some(v) => v.parse().unwrap(),
    };
    if env("D2R_HOLD").as_deref() == Some("open") {
        emit("HOLD", "open");
        hold();
    }
    let mut staged = env("D2R_HOLD").as_deref() == Some("staged");
    let mut out = Vec::new();
    for o in env("D2R_PLAN").unwrap().split(',') {
        let (c, f) = o.split_once(':').unwrap();
        let r = offer(
            &mode,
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

/// Seeds version 1 (cycle 1); `D2R_CLEAN` removes the listed versions;
/// `D2R_MAINT=compact` commits a compaction (a maintenance version).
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
        emit("ADMIN", &format!("removed={}", stats.old_versions));
    } else if env("D2R_MAINT").is_some() {
        let mut ds = Dataset::open(&path).await.unwrap();
        let m = compact_files(&mut ds, CompactionOptions::default(), None)
            .await
            .unwrap();
        emit(
            "ADMIN",
            &format!(
                "compacted={},head=v{}",
                m.fragments_removed,
                ds.version().version
            ),
        );
    } else {
        InsertBuilder::new(path.as_str())
            .execute(vec![batch(1, 0, 0x11)])
            .await
            .unwrap();
        emit("ADMIN", "seeded");
    }
}

/// The head and every cycle batch in it, in cycle order: `c/b/fill`.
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
    let mut rows: BTreeMap<(u64, u64, u8), usize> = BTreeMap::new();
    for b in &batches {
        let c = b.column(0).as_any().downcast_ref::<UInt64Array>().unwrap();
        let base = b.column(1).as_any().downcast_ref::<UInt64Array>().unwrap();
        let f = b.column(2).as_any().downcast_ref::<UInt8Array>().unwrap();
        for i in 0..b.num_rows() {
            *rows
                .entry((c.value(i), base.value(i), f.value(i)))
                .or_default() += 1;
        }
    }
    let rows: Vec<String> = rows
        .iter()
        .map(|((c, b, f), n)| format!("c{c}/b{b}/{f:02x}x{}", n / 2))
        .collect();
    emit(
        "READ",
        &format!("head=v{};{}", ds.version().version, rows.join(",")),
    );
}

fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("r11p")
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
    .env("D2R_DATASET", dir.join("p.lance"))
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

fn run(dir: &Path, mode: &str, read: &str, plan: &str) -> String {
    once(
        dir,
        "phase_pub",
        "WAL",
        &[("D2R_MODE", mode), ("D2R_READ", read), ("D2R_PLAN", plan)],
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

fn held(dir: &Path, mode: &str, read: &str, plan: &str, at: &str) -> Held {
    let mut child = cmd(
        "phase_pub",
        dir,
        &[
            ("D2R_MODE", mode),
            ("D2R_READ", read),
            ("D2R_PLAN", plan),
            ("D2R_HOLD", at),
        ],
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
    fn go(&mut self) {
        writeln!(self.child.stdin.as_mut().unwrap(), "go").unwrap();
    }
    fn release(mut self) -> String {
        self.go();
        self.collect()
    }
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

fn seed(dir: &Path) {
    assert_eq!(once(dir, "phase_admin", "ADMIN", &[]), "seeded");
}

/// Both workers staged on read version 1, released together.
fn race(dir: &Path, mode: &str, plan_a: &str, plan_b: &str) -> (String, String) {
    let mut a = held(dir, mode, "1", plan_a, "staged");
    let mut b = held(dir, mode, "1", plan_b, "staged");
    a.go();
    b.go();
    (a.collect(), b.collect())
}

const ROUNDS: usize = 8;
const MODES: [&str; 4] = ["strict", "cas", "assert", "merge"];

/// Prints one line per mode and returns the outcomes, so each test asserts
/// the expected table explicitly.
fn table(
    name: &str,
    f: impl Fn(&str) -> (String, String),
) -> BTreeMap<&'static str, (String, String)> {
    let mut t = BTreeMap::new();
    for m in MODES {
        let (wal, store) = f(m);
        println!("{name} {m:7} WAL: {wal}\n{name} {m:7} store: {store}");
        t.insert(m, (wal, store));
    }
    t
}

/// P1. Concurrent conflicting publication: two workers stage a different
/// cycle 2 on read version 1 and commit together, 8 rounds per mode.
#[test]
fn p1_concurrent_conflicting_publication() {
    for m in MODES {
        let mut wins = [0usize; 2];
        for round in 0..ROUNDS {
            let dir = workdir(&format!("p1-{m}-{round}"));
            seed(&dir);
            let (wa, wb) = race(&dir, m, "2:22", "2:33");
            let r = read(&dir);
            println!("P1[{m}][{round}] A: {wa}  B: {wb}  store: {r}");
            let ok = |s: &str| s.starts_with("c2:Ok(v2");
            let winner = match (ok(&wa), ok(&wb)) {
                (true, false) => 0,
                (false, true) => 1,
                other => panic!("{m}: expected exactly one Ok(v2): {other:?} {wa} {wb}"),
            };
            wins[winner] += 1;
            let loser = [&wb, &wa][winner];
            match m {
                "cas" => assert!(loser.starts_with("c2:HashConflict(head2)"), "{loser}"),
                _ => assert!(loser.starts_with("c2:Conflict("), "{m}: {loser}"),
            }
            let fill = ["22", "33"][winner];
            assert_eq!(r, format!("head=v2;c1/b0/11x1,c2/b1/{fill}x1"), "{m}");
        }
        println!("P1 {m} winners: A={} B={}", wins[0], wins[1]);
    }
}

/// P2/P3. Stale worker after ownership transfer: A stages cycle 2 (P2,
/// taken by B) or cycle 4 (P3, taken by nobody) on read version 1; B then
/// publishes cycles 2 and 3; A commits.
#[test]
fn p2_p3_stale_worker() {
    for (name, plan) in [("P2", "2:22"), ("P3", "4:44")] {
        let t = table(name, |m| {
            let dir = workdir(&format!("{name}-{m}"));
            seed(&dir);
            let a = held(&dir, m, "1", plan, "staged");
            let b2 = run(&dir, m, "1", "2:33");
            let b3 = run(&dir, m, "2", "3:3a");
            assert!(
                b2.starts_with("c2:Ok(v2") && b3.starts_with("c3:Ok(v3"),
                "{b2} {b3}"
            );
            (a.release(), read(&dir))
        });
        let stale_landed = |s: &str| s.contains("c2/b1/22") || s.contains("c4/b1/44");
        for m in ["strict", "cas"] {
            assert!(!stale_landed(&t[m].1), "{name} {m}: {:?}", t[m]);
        }
        if name == "P2" {
            assert!(
                t["strict"].0.starts_with("c2:Conflict("),
                "{:?}",
                t["strict"]
            );
            assert!(
                t["cas"].0.starts_with("c2:HashConflict(head3)"),
                "{:?}",
                t["cas"]
            );
            assert!(
                t["assert"].0.starts_with("c2:Conflict("),
                "{:?}",
                t["assert"]
            );
            assert!(t["merge"].0.starts_with("c2:Conflict("), "{:?}", t["merge"]);
        } else {
            assert!(
                t["strict"].0.starts_with("c4:Conflict("),
                "{:?}",
                t["strict"]
            );
            assert_eq!(t["cas"].0, "c4:Fenced(base1)");
            // The two key-based modes see disjoint keys and publish the stale
            // fresh-id batch: the C7 / I2 hazard survives them.
            assert!(t["assert"].0.starts_with("c4:Ok(v4"), "{:?}", t["assert"]);
            assert!(t["merge"].0.starts_with("c4:Ok(v4"), "{:?}", t["merge"]);
            assert!(stale_landed(&t["assert"].1) && stale_landed(&t["merge"].1));
        }
    }
}

/// P4. Duplicate identical publication, committed together, 8 rounds.
#[test]
fn p4_duplicate_identical_publication() {
    for m in MODES {
        for round in 0..ROUNDS {
            let dir = workdir(&format!("p4-{m}-{round}"));
            seed(&dir);
            let (wa, wb) = race(&dir, m, "2:22", "2:22");
            let r = read(&dir);
            println!("P4[{m}][{round}] A: {wa}  B: {wb}  store: {r}");
            assert_eq!(r, "head=v2;c1/b0/11x1,c2/b1/22x1", "{m}: {wa} {wb}");
            let (ok, other) = if wa.starts_with("c2:Ok(v2") {
                (&wa, &wb)
            } else {
                (&wb, &wa)
            };
            assert!(ok.starts_with("c2:Ok(v2"), "{m}: {wa} {wb}");
            match m {
                "cas" => assert_eq!(other, "c2:Reconciled(head2)"),
                _ => assert!(other.starts_with("c2:Conflict("), "{m}: {other}"),
            }
        }
    }
}

/// P5. Crash after publication, then redelivery: the same batch on its
/// original read version 1, the same batch re-frozen on the head (2), and a
/// different batch on the head.
#[test]
fn p5_crash_after_publication_then_redelivery() {
    let t = table("P5", |m| {
        let dir = workdir(&format!("p5-{m}"));
        seed(&dir);
        let wa = held(&dir, m, "1", "2:22", "after").kill();
        assert!(wa.starts_with("c2:Ok(v2"), "{m}: {wa}");
        let orig = run(&dir, m, "1", "2:22");
        let later = run(&dir, m, "head", "2:22");
        let other = run(&dir, m, "head", "2:33");
        (format!("{orig} | {later} | {other}"), read(&dir))
    });
    assert_eq!(
        t["cas"].0,
        "c2:Reconciled(head2) | c2:HashConflict(head2) | c2:HashConflict(head2)"
    );
    assert_eq!(t["cas"].1, "head=v2;c1/b0/11x1,c2/b1/22x1");
    // Strict alone has no identity: a batch re-frozen on the head publishes
    // a second cycle 2. So does the key assertion, which only compares
    // against commits after the submission's read version.
    for m in ["strict", "assert"] {
        assert!(t[m].0.starts_with("c2:Conflict("), "{m}: {:?}", t[m]);
        assert!(
            t[m].1.contains("c2/b2/22") && t[m].1.contains("c2/b3/33"),
            "{m}: {:?}",
            t[m]
        );
    }
    // Merge-insert on a declared key is refused on the stale read and
    // inserts nothing on a current one: dedup by data, not by history.
    assert!(t["merge"].0.starts_with("c2:Conflict("), "{:?}", t["merge"]);
    assert!(
        t["merge"].0.ends_with("c2:Ok(v3,+0) | c2:Ok(v4,+0)"),
        "{:?}",
        t["merge"]
    );
    assert_eq!(t["merge"].1, "head=v4;c1/b0/11x1,c2/b1/22x1");
}

/// P6. A maintenance version (compaction) lands between a legitimate
/// worker's read and its commit.
#[test]
fn p6_maintenance_between_read_and_commit() {
    let t = table("P6", |m| {
        let dir = workdir(&format!("p6-{m}"));
        seed(&dir);
        assert!(run(&dir, m, "1", "2:22").starts_with("c2:Ok(v2"));
        let a = held(&dir, m, "2", "3:3a", "staged");
        let maint = once(&dir, "phase_admin", "ADMIN", &[("D2R_MAINT", "compact")]);
        (format!("{maint} | {}", a.release()), read(&dir))
    });
    // The price of strict publication: liveness, not safety.
    assert!(t["strict"].0.contains("c3:Conflict("), "{:?}", t["strict"]);
    assert!(t["cas"].0.ends_with("c3:Fenced(base2)"), "{:?}", t["cas"]);
    // Observed: the composite assertion is also refused after a compaction
    // (legacy Rewrite vs CompositeOperation), although the footprint-level
    // upstream test says a compaction is not an insert.
    assert!(t["assert"].0.contains("c3:Conflict("), "{:?}", t["assert"]);
    assert!(t["merge"].0.contains("c3:Ok(v5,+2)"), "{:?}", t["merge"]);
}

/// P7. Retention before a redelivery: cycles 2 and 3 land, version 2 is
/// cleaned up, then the cycle-2 batch is redelivered on its original read
/// version 1.
#[test]
fn p7_redelivery_across_a_retention_gap() {
    let t = table("P7", |m| {
        let dir = workdir(&format!("p7-{m}"));
        seed(&dir);
        assert!(run(&dir, m, "1", "2:22").starts_with("c2:Ok(v2"));
        assert!(run(&dir, m, "2", "3:3a").starts_with("c3:Ok(v3"));
        let cleaned = once(&dir, "phase_admin", "ADMIN", &[("D2R_CLEAN", "2")]);
        (
            format!("{cleaned} | {}", run(&dir, m, "1", "2:22")),
            read(&dir),
        )
    });
    assert_eq!(t["cas"].0, "removed=1 | c2:Reconciled(head3)");
    for m in ["strict", "assert", "merge"] {
        assert!(
            t[m].0.starts_with("removed=1 | c2:Conflict("),
            "{m}: {:?}",
            t[m]
        );
    }
    for m in MODES {
        assert!(
            t[m].1.ends_with("c1/b0/11x1,c2/b1/22x1,c3/b2/3ax1"),
            "{m}: no second cycle 2: {:?}",
            t[m]
        );
    }
}

/// P7b. Retention removes the redelivered frame's OWN base: cycles 2 and 3
/// land, versions 1 and 2 are cleaned up, then the cycle-2 batch (base 1) is
/// redelivered, together with a new cycle 4 offered on the same removed base.
/// FAILS IF: `cas` needs the base manifest to reconcile a cycle already at the
/// head, or publishes cycle 4 onto a base it can no longer read.
#[test]
fn p7b_redelivery_after_its_own_base_is_retired() {
    let t = table("P7b", |m| {
        let dir = workdir(&format!("p7b-{m}"));
        seed(&dir);
        assert!(run(&dir, m, "1", "2:22").starts_with("c2:Ok(v2"));
        assert!(run(&dir, m, "2", "3:3a").starts_with("c3:Ok(v3"));
        let cleaned = once(&dir, "phase_admin", "ADMIN", &[("D2R_CLEAN", "1,2")]);
        (
            format!("{cleaned} | {}", run(&dir, m, "1", "2:22,4:44")),
            read(&dir),
        )
    });
    assert_eq!(
        t["cas"].0,
        "removed=2 | c2:Reconciled(head3),c4:BaseGone(base1)"
    );
    for m in ["strict", "assert", "merge"] {
        assert_eq!(
            t[m].0, "removed=2 | c2:BaseGone(base1),c4:BaseGone(base1)",
            "{m}"
        );
    }
    for m in MODES {
        assert!(
            t[m].1.ends_with("c1/b0/11x1,c2/b1/22x1,c3/b2/3ax1"),
            "{m}: no second cycle 2, no cycle 4: {:?}",
            t[m]
        );
    }
}

/// Deletes every row of cycle `D2R_DELETE` at the head (a row-loss commit).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point"]
async fn phase_delete() {
    let mut ds = Dataset::open(&env("D2R_DATASET").unwrap()).await.unwrap();
    let c = env("D2R_DELETE").unwrap();
    ds.delete(&format!("cycle = {c}")).await.unwrap();
    emit(
        "ADMIN",
        &format!("deleted=c{c},head=v{}", ds.version().version),
    );
}

/// The chain check. For every cycle at the head, each cycle visible at its
/// frame's base version must still be at the head. Prints, per cycle,
/// `c{c}@b{base}:ok`, `:missing[..]` or `:unresolvable` (base version gone).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point"]
async fn phase_chain() {
    let path = env("D2R_DATASET").unwrap();
    let head = Dataset::open(&path).await.unwrap();
    let cycles_at = |ds: Dataset| async move {
        let batches: Vec<RecordBatch> = ds
            .scan()
            .try_into_stream()
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        let mut out = BTreeMap::new();
        for b in &batches {
            let c = b.column(0).as_any().downcast_ref::<UInt64Array>().unwrap();
            let base = b.column(1).as_any().downcast_ref::<UInt64Array>().unwrap();
            for i in 0..b.num_rows() {
                out.insert(c.value(i), base.value(i));
            }
        }
        out
    };
    let at_head = cycles_at(head.clone()).await;
    let mut verdicts = Vec::new();
    for (&c, &base) in &at_head {
        let v = match head.checkout_version(base).await {
            Err(_) if base > 0 => "unresolvable".to_string(),
            Err(_) => "ok".to_string(),
            Ok(ds) => {
                let missing: Vec<String> = cycles_at(ds)
                    .await
                    .keys()
                    .filter(|p| !at_head.contains_key(p))
                    .map(|p| format!("c{p}"))
                    .collect();
                if missing.is_empty() {
                    "ok".to_string()
                } else {
                    format!("missing{missing:?}")
                }
            }
        };
        verdicts.push(format!("c{c}@b{base}:{v}"));
    }
    emit(
        "CHAIN",
        &format!("head=v{};{}", head.version().version, verdicts.join(",")),
    );
}

fn chain(dir: &Path) -> String {
    once(dir, "phase_chain", "CHAIN", &[])
}

/// H1. Logical cycle identity survives maintenance, compaction and retention
/// under the `cas` composition. Cycles 2 and 3 land; a compaction commits a
/// maintenance version; cycle 4 is frozen on the post-maintenance head and
/// lands; every version but the head is cleaned up. Physical manifest
/// versions no longer follow cycle numbers, and the bases they recorded are
/// gone, but every frame is still at the head and none is non-authoritative:
/// under strict publication nothing else ever landed.
#[test]
fn h1_logical_identity_survives_maintenance_and_retention() {
    let dir = workdir("h1");
    seed(&dir);
    assert_eq!(run(&dir, "cas", "1", "2:22"), "c2:Ok(v2)");
    assert_eq!(run(&dir, "cas", "2", "3:3a"), "c3:Ok(v3)");
    let maint = once(&dir, "phase_admin", "ADMIN", &[("D2R_MAINT", "compact")]);
    let c4 = run(&dir, "cas", "head", "4:44");
    let before = chain(&dir);
    let cleaned = once(&dir, "phase_admin", "ADMIN", &[("D2R_CLEAN", "1,2,3,4")]);
    let after = chain(&dir);
    let r = read(&dir);
    println!("H1 maint: {maint}\nH1 c4: {c4}\nH1 chain before cleanup: {before}\nH1 cleanup: {cleaned}\nH1 chain after:  {after}\nH1 store: {r}");
    // The compaction committed two maintenance versions (v4, v5), so cycle 4
    // reads base 5 and lands at v6: manifest versions do not follow cycles.
    assert!(maint.ends_with("head=v5"), "{maint}");
    assert_eq!(c4, "c4:Ok(v6)");
    assert_eq!(before, "head=v6;c1@b0:ok,c2@b1:ok,c3@b2:ok,c4@b5:ok");
    assert_eq!(r, "head=v6;c1/b0/11x1,c2/b1/22x1,c3/b2/3ax1,c4/b5/44x1");
    // Retention removes the bases, not the frames: the chain check can no
    // longer be evaluated for c2 and c3, while every frame is still present.
    assert_eq!(cleaned, "removed=4");
    assert_eq!(
        after,
        "head=v6;c1@b0:ok,c2@b1:unresolvable,c3@b2:unresolvable,c4@b5:ok"
    );
}

/// H2. A missing whole cycle. Cycles 2, 3, 4 land; every row of cycle 3 is
/// deleted. With history retained, the chain check names the missing cycle
/// (it is visible at cycle 4's base and absent at the head). After the
/// bases are cleaned up, the head alone cannot tell a lost cycle from a gap
/// id, which the existing writer admits as legitimate (`cycle_sink.rs:895`).
/// A GAP WITNESS for whole-cycle completeness.
#[test]
fn h2_missing_whole_cycle() {
    let dir = workdir("h2");
    seed(&dir);
    assert_eq!(run(&dir, "cas", "1", "2:22"), "c2:Ok(v2)");
    assert_eq!(run(&dir, "cas", "2", "3:3a"), "c3:Ok(v3)");
    assert_eq!(run(&dir, "cas", "3", "4:44"), "c4:Ok(v4)");
    let del = once(&dir, "phase_delete", "ADMIN", &[("D2R_DELETE", "3")]);
    let detected = chain(&dir);
    let cleaned = once(&dir, "phase_admin", "ADMIN", &[("D2R_CLEAN", "1,2,3,4")]);
    let blind = chain(&dir);
    println!("H2 {del}\nH2 chain with history: {detected}\nH2 cleanup: {cleaned}\nH2 chain without: {blind}");
    assert_eq!(del, "deleted=c3,head=v5");
    assert_eq!(detected, "head=v5;c1@b0:ok,c2@b1:ok,c4@b3:missing[\"c3\"]");
    assert_eq!(
        blind,
        "head=v5;c1@b0:ok,c2@b1:unresolvable,c4@b3:unresolvable"
    );
}
