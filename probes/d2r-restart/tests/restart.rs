//! Milestone M1 (docs/d2r/08-composed-function-restart.md): one composed
//! native function, executed against a pinned source version, followed by a
//! process restart and an independently checked re-derivation.
//!
//! Every phase runs in its own OS process. The parent tests spawn this test
//! binary again with one of the `#[ignore]`d phase entry points and read the
//! single line it prints between `@@` markers:
//!
//! - `phase_write`: lands three lanes (`a`, `b`, `k`, 64 rows) through the
//!   cycle writer into a Lance dataset as one advance, runs the composed
//!   method over the values it landed, and prints the replay key. The key is
//!   the only thing the phase keeps besides the Lance dataset.
//! - `phase_extend`: restores the log, resumes it and lands new intake (`b`
//!   changed) as the next advance. It also prints the key of that version.
//! - `phase_rederive`: restores from Lance in a fresh process, rebuilds the
//!   method store, checks the key's source version and binding digest, runs
//!   the composition again and compares it against the key and against a
//!   scalar oracle computed directly from the raw values.
//!
//! The composed method is lance-graph-r2il's `ORDER_A` fixture
//! (`tests/integration/binding.rs`): `m = a < 5`, `s = SUM(b) where m`,
//! `t = s + 1`, `s = s * 2`. Four polyfill words over one immutable DT64
//! method; the answer is `[(4, 2s), (5, s + 1)]`.

use std::collections::BTreeMap;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

use lance_graph::graph::cycle_sink::LanceCycleWriter;
use lance_graph_contract::class_view::{ClassId, ClassView, WideFieldMask};
use lance_graph_contract::ontology::{DisplayTemplate, FieldRef};
use lance_graph_contract::set_rules::{Population, Truth};
use lance_graph_dt64::dr::{Focus, FrameRevisions, FrameStore, Guards, Scope, VersionClock};
use lance_graph_dt64::{
    AlgebraRef, Arg, BindStore, ClassSchema, Effect, Extent, MethodBinding, MethodId, RouteVersion,
    SchemaRev, SigRev, ValueDemand,
};
use lance_graph_dt64_lance::{restore, LaneValues, MapLog, OwnedLaneValues, Settled};
use lance_graph_intake::{ShapeConfig, Table};
use lance_graph_mask_risc::{Foreign, LaneRef, Planes};
use lance_graph_r2il::binding::{prepare, run, ExecPermit, FieldLanes, R2ilLens, Resolution};
use lance_graph_r2il::FoldDialect;
use lance_graph_supervisor::cycle_writer::cycle_writer;
use ogar_loco::{FnIndex, Vocabulary};
use ogar_r2il::{R2ILVocabulary, CONCEPT_R2IL_FOLD};

// ── the data ──

const OWNER: u32 = 42;
const N: usize = 64;
/// Intake fields: 0 `code`, 1 `a`, 2 `b`, 3 `k`.
const F_A: u8 = 1;
const F_B: u8 = 2;
const F_K: u8 = 3;

/// The owner binding: an intake table whose fields 1..=3 are the three lanes.
fn intake() -> Table {
    let rows: Vec<Vec<Option<&str>>> = vec![vec![Some("K01"), Some("1"), Some("2"), Some("3")]];
    Table::from_rows(
        "m1",
        0x0301_0000,
        &["code", "a", "b", "k"],
        &rows,
        &ShapeConfig::default(),
    )
    .unwrap()
}

struct Data {
    a: Vec<i32>,
    b: Vec<i32>,
    k: Vec<u32>,
}

/// The values of source version `v`. Version 2 changes `b` on every row.
fn data(v: u64) -> Data {
    Data {
        a: (0..N).map(|i| (i % 37) as i32 - 10).collect(),
        b: (0..N)
            .map(|i| ((7 * i) % 23) as i32 + if v >= 2 { 100 } else { 0 })
            .collect(),
        k: (0..N).map(|i| (i % 5) as u32).collect(),
    }
}

/// The scalar oracle, written from the method's meaning, not from R2IL:
/// `s = SUM(b where a < 5)`, answer `[(4, 2s), (5, s + 1)]`.
fn oracle(a: &[i32], b: &[i32]) -> Vec<(u8, i64)> {
    let s: i64 = a
        .iter()
        .zip(b)
        .filter(|(a, _)| **a < 5)
        .map(|(_, b)| i64::from(*b))
        .sum();
    vec![(4, 2 * s), (5, s + 1)]
}

// ── the composed method (from lance-graph-r2il tests/integration/binding.rs) ──

const CLASS: u32 = 0x7F0B_0001;
const CLASS_VIEW: ClassId = 0x7F0B;
const LENS: u32 = (CONCEPT_R2IL_FOLD as u32) << 16;
const REV: SchemaRev = SchemaRev(1);
const R2IL: R2ilLens = R2ilLens {
    lens: LENS,
    schema_rev: REV,
};
const FIELDS: [&str; 6] = ["a", "b", "k", "m", "s", "t"];
const LANES: [Option<u16>; 6] = [Some(0), Some(1), Some(2), None, None, None];
const WORDS: [&str; 4] = ["SUM", "IntSLess", "IntAdd", "IntMult"];
const W_SUM: u8 = 0;
const W_LT: u8 = 1;
const W_ADD: u8 = 2;
const W_MUL: u8 = 3;
const METHOD: u32 = 1;
const FOCUS: Focus = Focus { revision: 1 };
const SCOPE: Scope = Scope { id: 1 };
const POSITION: u16 = 3;

struct Views {
    class: Vec<FieldRef>,
    lens: Vec<FieldRef>,
}

fn refs(labels: &[&str], ns: &str) -> Vec<FieldRef> {
    labels
        .iter()
        .map(|l| FieldRef::new(format!("lab:{ns}/{l}"), (*l).to_string()))
        .collect()
}

impl ClassView for Views {
    fn fields(&self, class: ClassId) -> &[FieldRef] {
        match class {
            CLASS_VIEW => &self.class,
            c if c == CONCEPT_R2IL_FOLD => &self.lens,
            _ => &[],
        }
    }
    fn template(&self, _class: ClassId) -> DisplayTemplate {
        DisplayTemplate::Card
    }
    fn dolce_category_id(&self, _class: ClassId) -> u8 {
        0
    }
}

fn views() -> Views {
    Views {
        class: refs(&FIELDS, "class"),
        lens: refs(&WORDS, "r2il"),
    }
}

/// The lens arities, read from OGAR by label.
fn arities() -> Vec<u8> {
    WORDS
        .iter()
        .map(|w| {
            (0..=u8::MAX)
                .map(FnIndex)
                .find(|&f| R2ILVocabulary.name(f) == Some(*w))
                .and_then(|f| R2ILVocabulary.stack_arity(f))
                .expect("every word is an R2IL opcode")
        })
        .collect()
}

fn step(target: u8, word: u8, args: Vec<Arg>) -> Effect {
    Effect {
        target,
        algebra: AlgebraRef { lens: LENS, word },
        args,
    }
}

/// The method as written, or (`changed`) with the threshold moved to 6.
fn method(changed: bool) -> MethodBinding {
    let threshold = if changed { 6 } else { 5 };
    MethodBinding {
        id: MethodId(METHOD),
        sig_rev: SigRev(1),
        name: "m1".into(),
        on: WideFieldMask::from_positions(&[0, 1]),
        when: None,
        reads: WideFieldMask::from_positions(&[0, 1]),
        effects: vec![
            step(3, W_LT, vec![Arg::Field(0), Arg::Const(threshold)]),
            step(4, W_SUM, vec![Arg::Field(3), Arg::Field(1)]),
            step(5, W_ADD, vec![Arg::Field(4), Arg::Const(1)]),
            step(4, W_MUL, vec![Arg::Field(4), Arg::Const(2)]),
        ],
        population: Population::Distinct,
        truth: Truth::TwoValued,
        demand: ValueDemand::Values,
    }
}

fn store_for(changed: bool) -> (BindStore, RouteVersion) {
    let mut s = BindStore::new();
    s.declare_algebra(LENS, REV, Extent::DR64_CUBE, arities())
        .unwrap();
    let schema = ClassSchema {
        schema_rev: REV,
        field_count: FIELDS.len(),
        extent: Extent::DR64_CUBE,
    };
    s.register(&views(), CLASS, schema, vec![method(changed)])
        .unwrap();
    let v = s.route(POSITION, CLASS).unwrap();
    (s, v)
}

fn store(changed: bool) -> (BindStore, RouteVersion) {
    store_for(changed)
}

/// What one composed run returns: the plan id, the binding digest and the
/// answer, or the refusal as text.
struct Run {
    plan: u64,
    digest: u128,
    values: Vec<(u8, i64)>,
}

/// Prepare and run the composition over the given lanes, under a frame whose
/// source revision is `source`. `route_skew` presents a route version the
/// store never issued.
fn compose(
    store: &BindStore,
    route: RouteVersion,
    source: u64,
    a: &[i32],
    b: &[i32],
    k: &[u32],
    route_skew: bool,
) -> Result<Run, String> {
    compose_with(
        store,
        route,
        source,
        a,
        b,
        k,
        Controls {
            route_skew,
            ..Controls::default()
        },
    )
}

/// Negative controls applied inside one composed run.
#[derive(Default, Clone, Copy)]
struct Controls {
    /// Present a route version the store never issued.
    route_skew: bool,
    /// Present a `MethodRef` issued by another store holding the same binding.
    foreign_store: bool,
    /// Run with an empty `ExecPermit`.
    no_permit: bool,
}

fn controls() -> Controls {
    Controls {
        route_skew: env("D2R_ROUTE_SKEW").is_some(),
        foreign_store: env("D2R_FOREIGN_STORE").is_some(),
        no_permit: env("D2R_NO_PERMIT").is_some(),
    }
}

fn compose_with(
    store: &BindStore,
    route: RouteVersion,
    source: u64,
    a: &[i32],
    b: &[i32],
    k: &[u32],
    c: Controls,
) -> Result<Run, String> {
    let route_skew = c.route_skew;
    let views = views();
    let frames = FrameStore::new(FrameRevisions {
        source,
        relation_map: 1,
        coordinates: 1,
    });
    // A second store with the identical binding: what another process holds.
    let other = c.foreign_store.then(|| store_for(false).0);
    let mref = other
        .as_ref()
        .unwrap_or(store)
        .method_ref(CLASS, MethodId(METHOD))
        .unwrap();
    let guards = Guards {
        frame: frames.seal(),
        focus: FOCUS,
        scope: SCOPE,
    };
    let route = if route_skew {
        RouteVersion(route.0 + 1)
    } else {
        route
    };
    let plan = prepare(
        store,
        &views,
        R2IL,
        &Resolution {
            method: &mref,
            schema_rev: REV,
            route: (route, POSITION),
            guards: &guards,
        },
        &frames,
        (FOCUS, SCOPE),
    )
    .map_err(|e| format!("prepare:{e:?}"))?;
    let lanes = [LaneRef::I32(a), LaneRef::I32(b), LaneRef::U32(k)];
    let planes = Planes {
        n_rows: a.len(),
        masks: &[],
        lanes: &lanes,
    };
    let foreign = Foreign::NONE;
    let mut d = FoldDialect::new(&planes, &foreign);
    let receipt = run(
        &plan,
        store,
        &frames,
        (FOCUS, SCOPE),
        &if c.no_permit {
            ExecPermit::default()
        } else {
            ExecPermit {
                methods: vec![mref.clone()],
            }
        },
        FieldLanes { lanes: &LANES },
        &mut d,
    )
    .map_err(|e| format!("run:{e:?}"))?;
    assert_eq!(receipt.frame.source, source, "the receipt names the source");
    Ok(Run {
        plan: receipt.plan_id,
        digest: mref.stamp.binding(),
        values: receipt.output.values,
    })
}

// ── the replay key ──

/// What is kept across the restart besides the Lance dataset: the source
/// version, the Lance head, the binding digest, the plan id and the answer.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    version: u64,
    lance: u64,
    digest: u128,
    plan: u64,
    values: Vec<(u8, i64)>,
}

impl Key {
    fn line(&self) -> String {
        let v: Vec<String> = self
            .values
            .iter()
            .map(|(f, x)| format!("{f}:{x}"))
            .collect();
        format!(
            "version={};lance={};digest={:032x};plan={:016x};values={}",
            self.version,
            self.lance,
            self.digest,
            self.plan,
            v.join(",")
        )
    }
    fn parse(s: &str) -> Key {
        let m: BTreeMap<&str, &str> = s.split(';').map(|kv| kv.split_once('=').unwrap()).collect();
        Key {
            version: m["version"].parse().unwrap(),
            lance: m["lance"].parse().unwrap(),
            digest: u128::from_str_radix(m["digest"], 16).unwrap(),
            plan: u64::from_str_radix(m["plan"], 16).unwrap(),
            values: m["values"]
                .split(',')
                .map(|p| {
                    let (f, x) = p.split_once(':').unwrap();
                    (f.parse().unwrap(), x.parse().unwrap())
                })
                .collect(),
        }
    }
}

fn emit(tag: &str, body: &str) {
    println!("@@{tag}={body}@@");
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn dataset() -> String {
    env("D2R_DATASET").expect("D2R_DATASET")
}

/// Land one version's three lane tiles as one advance.
async fn land(log: &mut MapLog, version: u64, d: &Data) -> RouteVersion {
    let t = intake();
    let binding = t.witness().binding.clone();
    let p = [u64::MAX];
    let v = log
        .advance_lanes(
            version,
            1,
            vec![],
            &binding,
            &[
                (F_A, 0, LaneValues::I32(&d.a), &p),
                (F_B, 0, LaneValues::I32(&d.b), &p),
                (F_K, 0, LaneValues::U32(&d.k), &p),
            ],
        )
        .unwrap();
    match log.settle_next().await {
        Some(Settled::Applied(x)) if x == v => v,
        other => panic!("advance {version} did not seal: {other:?}"),
    }
}

/// The key of `version`, computed at write time over the values just landed.
fn key_of(version: u64, lance: u64, d: &Data) -> Key {
    let (s, route) = store(false);
    let r = compose(&s, route, version, &d.a, &d.b, &d.k, false).unwrap();
    Key {
        version,
        lance,
        digest: r.digest,
        plan: r.plan,
        values: r.values,
    }
}

// ── phase entry points (run only as child processes) ──

#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the m1_* tests"]
async fn phase_write() {
    emit("PID", &std::process::id().to_string());
    let sink = LanceCycleWriter::open(dataset()).await.unwrap();
    let head = sink.head();
    let (writer, handle) = cycle_writer(sink, head, 8);
    let d = data(1);
    let (exit, v) = tokio::join!(writer.run(), async {
        let mut log = MapLog::create(handle, OWNER, 1, 1, VersionClock::new()).unwrap();
        land(&mut log, 1, &d).await
    });
    assert_eq!(v, RouteVersion(1));
    emit("KEY", &key_of(v.0, exit.sink.head().0, &d).line());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the m1_* tests"]
async fn phase_extend() {
    emit("PID", &std::process::id().to_string());
    let sink = LanceCycleWriter::open(dataset()).await.unwrap();
    let restored = restore(&sink, OWNER, VersionClock::new()).await.unwrap();
    let head = sink.head();
    let (writer, handle) = cycle_writer(sink, head, 8);
    // `D2R_SAME=1`: re-drive the version-1 intake (what a worker does that
    // lost the acknowledgement of a committed advance).
    let same = env("D2R_SAME").is_some();
    let d = data(if same { 1 } else { 2 });
    let (exit, v) = tokio::join!(writer.run(), async {
        let mut log = MapLog::resume(restored, handle, OWNER);
        land(&mut log, if same { 1 } else { 2 }, &d).await
    });
    assert_eq!(v, RouteVersion(2));
    emit("KEY", &key_of(v.0, exit.sink.head().0, &d).line());
}

fn i32s(lanes: &lance_graph_dt64_lance::LaneTiles, lane: u16) -> Result<Vec<i32>, String> {
    match lanes.get(&(lane, 0)) {
        Some((OwnedLaneValues::I32(v), p)) if p == &[u64::MAX] => Ok(v.clone()),
        Some((other, _)) => Err(format!("lane-shape:{lane}:{other:?}")
            .chars()
            .take(60)
            .collect()),
        None => Err(format!("lane-missing:{lane}")),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the m1_* tests"]
async fn phase_rederive() {
    emit("PID", &std::process::id().to_string());
    let key = Key::parse(&env("D2R_KEY").expect("D2R_KEY"));
    let outcome = rederive(&key).await;
    emit("OUTCOME", &outcome);
}

async fn rederive(key: &Key) -> String {
    let t0 = Instant::now();
    let sink = LanceCycleWriter::open(dataset()).await.unwrap();
    let restored = match restore(&sink, OWNER, VersionClock::new()).await {
        Ok(r) => r,
        Err(e) => return format!("refused:restore:{e:?}").chars().take(120).collect(),
    };
    let restore_us = t0.elapsed().as_micros();
    // The source version: restore serves each tile only as of its last
    // write, so a key pinned to an older version cannot be re-derived.
    if env("D2R_NO_SOURCE_CHECK").is_none() && restored.last.0 != key.version {
        return format!(
            "refused:source-moved:pinned={}:restored={}",
            key.version, restored.last.0
        );
    }
    let t = intake();
    let binding = t.witness().binding.clone();
    let lane = |f: u8| binding.addr(f).unwrap().lane;
    let a = match i32s(&restored.lanes, lane(F_A)) {
        Ok(v) => v,
        Err(e) => return format!("refused:{e}"),
    };
    let b = match i32s(&restored.lanes, lane(F_B)) {
        Ok(v) => v,
        Err(e) => return format!("refused:{e}"),
    };
    let k = match restored.lanes.get(&(lane(F_K), 0)) {
        Some((OwnedLaneValues::U32(v), p)) if p == &[u64::MAX] => v.clone(),
        _ => return "refused:lane-shape:k".into(),
    };
    let (store, route) = store(env("D2R_METHOD").as_deref() == Some("changed"));
    let digest = store
        .method_ref(CLASS, MethodId(METHOD))
        .unwrap()
        .stamp
        .binding();
    if env("D2R_NO_DIGEST_CHECK").is_none() && digest != key.digest {
        return format!(
            "refused:digest:pinned={:032x}:now={digest:032x}",
            key.digest
        );
    }
    let t1 = Instant::now();
    let r = match compose_with(&store, route, restored.last.0, &a, &b, &k, controls()) {
        Ok(r) => r,
        Err(e) => return format!("refused:{e}"),
    };
    let compose_us = t1.elapsed().as_micros();
    let oracle_raw = oracle(&a, &b);
    emit(
        "MEASURE",
        &format!(
            "restore_us={restore_us};compose_us={compose_us};lance_head={};vm_hwm_kb={}",
            sink.head().0,
            vm_hwm_kb()
        ),
    );
    format!(
        "rederived:values={}:plan_same={}:matches_key={}:matches_oracle={}",
        r.values
            .iter()
            .map(|(f, x)| format!("{f}/{x}"))
            .collect::<Vec<_>>()
            .join(","),
        r.plan == key.plan,
        r.values == key.values,
        r.values == oracle_raw
    )
}

// ── the parent tests ──

struct Child {
    pid: u32,
    body: String,
}

fn spawn(phase: &str, dir: &PathBuf, extra: &[(&str, &str)]) -> Child {
    let child = spawn_inner(phase, dir, extra);
    child
}

fn spawn_inner(phase: &str, dir: &PathBuf, extra: &[(&str, &str)]) -> Child {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args([
        "--ignored",
        "--exact",
        phase,
        "--nocapture",
        "--test-threads=1",
    ])
    .env("D2R_DATASET", dir.join("m1.lance"));
    for (k, v) in extra {
        c.env(k, v);
    }
    let out = c.output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{phase} failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let field = |tag: &str| -> String {
        let start = stdout
            .find(&format!("@@{tag}="))
            .unwrap_or_else(|| panic!("{phase}: no {tag} in\n{stdout}"))
            + tag.len()
            + 3;
        let end = start + stdout[start..].find("@@").unwrap();
        stdout[start..end].to_string()
    };
    if let Some(i) = stdout.find("@@MEASURE=") {
        let m = &stdout[i + 10..];
        println!("{phase} MEASURE {}", &m[..m.find("@@").unwrap()]);
    }
    let tag = if phase == "phase_rederive" {
        "OUTCOME"
    } else {
        "KEY"
    };
    Child {
        pid: field("PID").parse().unwrap(),
        body: field(tag),
    }
}

/// A fresh, empty directory for one test's dataset.
fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// FAILS IF: the answer re-derived in a new process after restore differs
/// from the answer computed before the restart, from the scalar oracle over
/// the raw values, or from the plan the key names; or the phases share a
/// process.
#[test]
fn m1_restart_rederives_the_pinned_answer() {
    let dir = workdir("m1_rederive");
    let w = spawn("phase_write", &dir, &[]);
    let key = Key::parse(&w.body);
    println!("M1 write pid {}: key {}", w.pid, w.body);
    let d = data(1);
    assert_eq!(key.values, oracle(&d.a, &d.b), "written answer = oracle");
    assert!(key.values[0].1 > 0, "the fixture must select rows");

    let r = spawn("phase_rederive", &dir, &[("D2R_KEY", &w.body)]);
    println!("M1 rederive pid {}: {}", r.pid, r.body);
    assert_ne!(w.pid, r.pid, "a real restart: two processes");
    assert!(
        r.body.starts_with("rederived:")
            && r.body.contains("plan_same=true")
            && r.body.contains("matches_key=true")
            && r.body.contains("matches_oracle=true"),
        "{}",
        r.body
    );
}

/// FAILS IF: a re-derivation under a changed method is not refused by the
/// binding digest. The second half shows the check is what stands between
/// the key and a silently different answer.
#[test]
fn m1_changed_method_is_refused_by_the_digest() {
    let dir = workdir("m1_changed");
    let w = spawn("phase_write", &dir, &[]);
    let r = spawn(
        "phase_rederive",
        &dir,
        &[("D2R_KEY", &w.body), ("D2R_METHOD", "changed")],
    );
    println!("M1 changed method: {}", r.body);
    assert!(r.body.starts_with("refused:digest:"), "{}", r.body);

    let unchecked = spawn(
        "phase_rederive",
        &dir,
        &[
            ("D2R_KEY", &w.body),
            ("D2R_METHOD", "changed"),
            ("D2R_NO_DIGEST_CHECK", "1"),
        ],
    );
    println!("M1 changed method, digest unchecked: {}", unchecked.body);
    assert!(
        unchecked.body.contains("matches_key=false"),
        "without the digest the changed method answers differently: {}",
        unchecked.body
    );
}

/// FAILS IF: new intake does not change the current answer, or a key pinned
/// to the older version is served from the newer lanes instead of refused.
/// Observes gap 1: restore has no past-version lane read.
#[test]
fn m1_new_intake_moves_the_source_and_the_pinned_version_is_not_served() {
    let dir = workdir("m1_intake");
    let w1 = spawn("phase_write", &dir, &[]);
    let w2 = spawn("phase_extend", &dir, &[]);
    let (k1, k2) = (Key::parse(&w1.body), Key::parse(&w2.body));
    println!("M1 v1 {} | v2 {}", w1.body, w2.body);
    assert_eq!((k1.version, k2.version), (1, 2));
    assert!(k2.lance > k1.lance, "one more Lance version");
    assert_eq!(k1.digest, k2.digest, "same method");
    assert_ne!(k1.values, k2.values, "new intake changes the answer");

    let current = spawn("phase_rederive", &dir, &[("D2R_KEY", &w2.body)]);
    println!("M1 current key: {}", current.body);
    assert!(
        current.body.contains("matches_key=true"),
        "{}",
        current.body
    );

    let pinned = spawn("phase_rederive", &dir, &[("D2R_KEY", &w1.body)]);
    println!("M1 pinned v1 after v2: {}", pinned.body);
    assert_eq!(pinned.body, "refused:source-moved:pinned=1:restored=2");

    let unchecked = spawn(
        "phase_rederive",
        &dir,
        &[("D2R_KEY", &w1.body), ("D2R_NO_SOURCE_CHECK", "1")],
    );
    println!("M1 pinned v1, source unchecked: {}", unchecked.body);
    assert!(
        unchecked.body.contains("matches_key=false"),
        "without the source check v2's lanes answer the v1 key: {}",
        unchecked.body
    );
}

/// FAILS IF: a route version the store never issued is accepted.
#[test]
fn m1_skewed_route_is_refused_after_restart() {
    let dir = workdir("m1_route");
    let w = spawn("phase_write", &dir, &[]);
    let r = spawn(
        "phase_rederive",
        &dir,
        &[("D2R_KEY", &w.body), ("D2R_ROUTE_SKEW", "1")],
    );
    println!("M1 skewed route: {}", r.body);
    assert!(r.body.starts_with("refused:prepare:"), "{}", r.body);
}

// ── fault schedules: explicit sync points, external SIGKILL ──
//
// A child that reaches a named point prints `@@HOLD=<point>@@` and blocks on
// its stdin, which the supervisor holds open and never writes. The supervisor
// waits for that line, then sends SIGKILL. No sleeps place a fault.

fn hold(point: &str) {
    emit("HOLD", point);
    let mut line = String::new();
    // Blocks this thread, and with it every future polled by this task.
    let _ = std::io::stdin().lock().read_line(&mut line);
    panic!("the supervisor was expected to kill this process at {point}");
}

fn vm_hwm_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0)
}

/// Lands version 1, holding at the point `D2R_HOLD` names:
/// - `before-boundary`: the dataset is open, no cycle has been submitted;
/// - `before-commit`: genesis and the advance are submitted to the writer, but
///   the writer shares this task and is never polled again, so nothing seals;
/// - `after-commit`: the advance has sealed (`Settled::Applied`), the replay
///   key has not been handed back (the acknowledgement).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the k* tests"]
async fn phase_hold() {
    emit("PID", &std::process::id().to_string());
    let point = env("D2R_HOLD").expect("D2R_HOLD");
    let sink = LanceCycleWriter::open(dataset()).await.unwrap();
    if point == "before-boundary" {
        hold(&point);
    }
    let head = sink.head();
    let (writer, handle) = cycle_writer(sink, head, 8);
    let d = data(1);
    let t = intake();
    let binding = t.witness().binding.clone();
    let p = [u64::MAX];
    let (_exit, ()) = tokio::join!(writer.run(), async {
        let mut log = MapLog::create(handle, OWNER, 1, 1, VersionClock::new()).unwrap();
        let v = log
            .advance_lanes(
                1,
                1,
                vec![],
                &binding,
                &[
                    (F_A, 0, LaneValues::I32(&d.a), &p),
                    (F_B, 0, LaneValues::I32(&d.b), &p),
                    (F_K, 0, LaneValues::U32(&d.k), &p),
                ],
            )
            .unwrap();
        if point == "before-commit" {
            hold(&point);
        }
        assert!(matches!(log.settle_next().await, Some(Settled::Applied(x)) if x == v));
        if point == "after-commit" {
            hold(&point);
        }
        panic!("unknown hold point {point}");
    });
}

/// Reports what a fresh process restores: the last sealed version, the lane
/// tiles and the Lance head; or the restore error.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the k* tests"]
async fn phase_inspect() {
    emit("PID", &std::process::id().to_string());
    let sink = LanceCycleWriter::open(dataset()).await.unwrap();
    let head = sink.head().0;
    let body = match restore(&sink, OWNER, VersionClock::new()).await {
        Ok(r) => format!("last={};tiles={};head={head}", r.last.0, r.lanes.len()),
        Err(e) => format!("error={e:?};head={head}")
            .chars()
            .take(160)
            .collect(),
    };
    emit("INSPECT", &body);
}

/// Re-derives the current answer and performs one external effect with it:
/// appends one line to the file `D2R_OUTBOX`. With `D2R_HOLD=after-effect` it
/// holds after the effect and before any completion record.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the k* tests"]
async fn phase_effect() {
    emit("PID", &std::process::id().to_string());
    let sink = LanceCycleWriter::open(dataset()).await.unwrap();
    let r = restore(&sink, OWNER, VersionClock::new()).await.unwrap();
    let t = intake();
    let binding = t.witness().binding.clone();
    let lane = |f: u8| binding.addr(f).unwrap().lane;
    let a = i32s(&r.lanes, lane(F_A)).unwrap();
    let b = i32s(&r.lanes, lane(F_B)).unwrap();
    let k = match r.lanes.get(&(lane(F_K), 0)) {
        Some((OwnedLaneValues::U32(v), _)) => v.clone(),
        _ => panic!("k"),
    };
    let (s, route) = store(false);
    let run = compose(&s, route, r.last.0, &a, &b, &k, false).unwrap();
    let line = format!("version={} values={:?}\n", r.last.0, run.values);
    let outbox = env("D2R_OUTBOX").expect("D2R_OUTBOX");
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&outbox)
        .unwrap();
    f.write_all(line.as_bytes()).unwrap();
    f.sync_all().unwrap();
    if env("D2R_HOLD").as_deref() == Some("after-effect") {
        hold("after-effect");
    }
    emit("EFFECT", line.trim_end());
}

/// Spawns `phase`, waits for its HOLD line, sends SIGKILL, and returns the
/// child's pid and the signal that ended it.
fn spawn_and_kill(
    phase: &str,
    dir: &PathBuf,
    extra: &[(&str, &str)],
) -> (u32, Option<i32>, String) {
    use std::os::unix::process::ExitStatusExt;
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args([
        "--ignored",
        "--exact",
        phase,
        "--nocapture",
        "--test-threads=1",
    ])
    .env("D2R_DATASET", dir.join("m1.lance"))
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    for (k, v) in extra {
        c.env(k, v);
    }
    let mut child = c.spawn().unwrap();
    let stdin = child.stdin.take(); // held open: the child blocks reading it
    let out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut point = None;
    for line in out.lines() {
        let line = line.unwrap();
        if let Some(i) = line.find("@@HOLD=") {
            let rest = &line[i + 7..];
            point = Some(rest[..rest.find("@@").unwrap()].to_string());
            break;
        }
    }
    let point = point.unwrap_or_else(|| panic!("{phase} exited before its hold point"));
    let pid = child.id();
    child.kill().unwrap(); // SIGKILL
    let status = child.wait().unwrap();
    drop(stdin);
    (pid, status.signal(), point)
}

/// Runs `phase` to completion and returns (success, the marked fields).
fn spawn_raw(phase: &str, dir: &PathBuf, extra: &[(&str, &str)]) -> (bool, String) {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args([
        "--ignored",
        "--exact",
        phase,
        "--nocapture",
        "--test-threads=1",
    ])
    .env("D2R_DATASET", dir.join("m1.lance"));
    for (k, v) in extra {
        c.env(k, v);
    }
    let out = c.output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let marks: Vec<&str> = stdout
        .split("@@")
        .filter(|s| s.contains('=') && !s.contains('\n'))
        .collect();
    // The panic line and the message line after it.
    let lines: Vec<&str> = stdout.lines().chain(stderr.lines()).collect();
    let panic: String = lines
        .iter()
        .position(|l| l.contains("panicked"))
        .map(|i| lines[i..(i + 2).min(lines.len())].join(" "))
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect();
    (
        out.status.success(),
        format!("{} | {panic}", marks.join(" ")),
    )
}

fn inspect(dir: &PathBuf) -> String {
    let (ok, body) = spawn_raw("phase_inspect", dir, &[]);
    assert!(ok, "{body}");
    let i = body.find("INSPECT=").unwrap() + 8;
    body[i..].split_whitespace().next().unwrap().to_string()
}

/// The key an uninterrupted run of version 1 would have handed back,
/// computed in this (supervisor) process from the generator, never from Lance.
fn expected_v1() -> Key {
    key_of(1, 0, &data(1))
}

/// K0. FAILS IF: a worker killed before submitting any cycle leaves a
/// restorable execution behind.
#[test]
fn k0_kill_before_first_durable_boundary_commits_nothing() {
    let dir = workdir("k0");
    let (pid, sig, point) = spawn_and_kill("phase_hold", &dir, &[("D2R_HOLD", "before-boundary")]);
    println!("K0 killed pid {pid} at {point}, signal {sig:?}");
    assert_eq!(sig, Some(9));
    let state = inspect(&dir);
    println!("K0 restored: {state}");
    let r = spawn(
        "phase_rederive",
        &dir,
        &[("D2R_KEY", &expected_v1().line())],
    );
    println!("K0 rederive: {}", r.body);
    assert!(r.body.starts_with("refused:"), "{}", r.body);
}

/// K1. FAILS IF: an advance submitted to the writer but not sealed when the
/// worker is killed is restored as committed.
#[test]
fn k1_kill_after_submit_before_commit_commits_nothing() {
    let dir = workdir("k1");
    let (pid, sig, point) = spawn_and_kill("phase_hold", &dir, &[("D2R_HOLD", "before-commit")]);
    println!("K1 killed pid {pid} at {point}, signal {sig:?}");
    assert_eq!(sig, Some(9));
    let state = inspect(&dir);
    println!("K1 restored: {state}");
    let r = spawn(
        "phase_rederive",
        &dir,
        &[("D2R_KEY", &expected_v1().line())],
    );
    println!("K1 rederive: {}", r.body);
    assert!(r.body.starts_with("refused:"), "{}", r.body);
}

/// K2. FAILS IF: a sealed advance does not survive the kill, or the fresh
/// process's re-derivation differs from the key and the scalar oracle the
/// supervisor computed without Lance.
#[test]
fn k2_kill_after_commit_before_ack_survives_and_rederives() {
    let dir = workdir("k2");
    let (pid, sig, point) = spawn_and_kill("phase_hold", &dir, &[("D2R_HOLD", "after-commit")]);
    println!("K2 killed pid {pid} at {point}, signal {sig:?}");
    assert_eq!(sig, Some(9));
    let state = inspect(&dir);
    println!("K2 restored: {state}");
    assert!(state.starts_with("last=1;tiles=3;"), "{state}");
    let key = expected_v1();
    let d = data(1);
    assert_eq!(key.values, oracle(&d.a, &d.b));
    let r = spawn("phase_rederive", &dir, &[("D2R_KEY", &key.line())]);
    println!("K2 rederive pid {}: {}", r.pid, r.body);
    assert_ne!(r.pid, pid);
    assert!(
        r.body.contains("plan_same=true")
            && r.body.contains("matches_key=true")
            && r.body.contains("matches_oracle=true"),
        "{}",
        r.body
    );
}

fn outbox_lines(path: &PathBuf) -> usize {
    std::fs::read_to_string(path)
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

/// K3. Kill after the external effect, before any completion record, then
/// re-drive. The probe asserts what the composition does today: the effect
/// runs twice, because nothing records its completion (F30, real kill).
#[test]
fn k3_kill_after_effect_before_ack_repeats_the_effect() {
    let dir = workdir("k3");
    let _ = spawn("phase_write", &dir, &[]);
    let outbox = dir.join("outbox.txt");
    let ob = outbox.to_str().unwrap();
    let (pid, sig, point) = spawn_and_kill(
        "phase_effect",
        &dir,
        &[("D2R_OUTBOX", ob), ("D2R_HOLD", "after-effect")],
    );
    println!(
        "K3 killed pid {pid} at {point}, signal {sig:?}; outbox {}",
        outbox_lines(&outbox)
    );
    assert_eq!(sig, Some(9));
    assert_eq!(
        outbox_lines(&outbox),
        1,
        "the effect happened before the kill"
    );
    let (ok, body) = spawn_raw("phase_effect", &dir, &[("D2R_OUTBOX", ob)]);
    assert!(ok, "{body}");
    println!("K3 re-drive: {body}; outbox {}", outbox_lines(&outbox));
    assert_eq!(outbox_lines(&outbox), 2, "the re-drive repeats the effect");
}

/// K3 control: no kill, one drive, one effect.
#[test]
fn k3_control_one_drive_one_effect() {
    let dir = workdir("k3c");
    let _ = spawn("phase_write", &dir, &[]);
    let outbox = dir.join("outbox.txt");
    let (ok, body) = spawn_raw(
        "phase_effect",
        &dir,
        &[("D2R_OUTBOX", outbox.to_str().unwrap())],
    );
    assert!(ok, "{body}");
    assert_eq!(outbox_lines(&outbox), 1);
}

/// Duplicate invocation after a completed one: the same write phase runs a
/// second time against the same dataset. Records what happens.
#[test]
fn d1_duplicate_invocation_after_restart() {
    let dir = workdir("d1");
    let first = spawn("phase_write", &dir, &[]);
    let before = inspect(&dir);
    let (ok, body) = spawn_raw("phase_write", &dir, &[]);
    let after = inspect(&dir);
    println!("D1 first {} | state {before}", first.body);
    println!("D1 second ok={ok}: {body}");
    println!("D1 state after second: {after}");
    // Pinned after observation (docs/d2r/08): a second `create` on the same
    // store collides with the stored genesis cycle (HashConflict), the
    // advance settles as OutcomeUnknown, and the store is unchanged.
    assert!(!ok);
    assert!(body.contains("did not seal: Some(OutcomeUnknown"), "{body}");
    assert_eq!(before, after);
    let _ = first;
}

/// Re-drive after a lost acknowledgement: the committed version-1 intake is
/// landed again through `resume`. Records whether anything dedups it.
#[test]
fn d2_redrive_of_committed_intake_after_restart() {
    let dir = workdir("d2");
    let w1 = spawn("phase_write", &dir, &[]);
    let w2 = spawn("phase_extend", &dir, &[("D2R_SAME", "1")]);
    let state = inspect(&dir);
    println!("D2 v1 {} | re-drive {} | state {state}", w1.body, w2.body);
    let (k1, k2) = (Key::parse(&w1.body), Key::parse(&w2.body));
    // Observed: nothing dedups the identical intake. It lands as version 2,
    // one more Lance version, with the same answer.
    assert_eq!(k2.version, 2);
    assert_eq!(k2.lance, k1.lance + 1);
    assert_eq!(k1.values, k2.values);
    assert!(state.starts_with("last=2;tiles=3;"), "{state}");
}

/// FAILS IF: a `MethodRef` issued by another store holding the same binding
/// is admitted after the restart.
#[test]
fn m1_foreign_store_is_refused_after_restart() {
    let dir = workdir("m1_foreign");
    let w = spawn("phase_write", &dir, &[]);
    let r = spawn(
        "phase_rederive",
        &dir,
        &[("D2R_KEY", &w.body), ("D2R_FOREIGN_STORE", "1")],
    );
    println!("M1 foreign store: {}", r.body);
    assert!(r.body.starts_with("refused:"), "{}", r.body);
}

/// FAILS IF: an empty `ExecPermit` runs the composition after the restart.
#[test]
fn m1_missing_permit_is_refused_after_restart() {
    let dir = workdir("m1_permit");
    let w = spawn("phase_write", &dir, &[]);
    let r = spawn(
        "phase_rederive",
        &dir,
        &[("D2R_KEY", &w.body), ("D2R_NO_PERMIT", "1")],
    );
    println!("M1 no permit: {}", r.body);
    assert!(r.body.starts_with("refused:run:NotPermitted"), "{}", r.body);
}

// ════════════════════════════════════════════════════════════════════════
// D2-R9 closure falsifiers (docs/d2r/09-semantic-closure.md)
// ════════════════════════════════════════════════════════════════════════

use lance_graph_contract::scheduler::DatasetVersion;
use lance_graph_dt64_lance::{SealedImages, LANE_ROW};
use lance_graph_planner::persist_sink::{
    CommitError, CommitOutcome, CycleFrame, CycleId, DetachedCycleBatch, FrameMeta, LandedSlot,
    SweepSlot, WalSink, WriteFailed,
};

/// A read-only view of a sealed store that ends at cycle `through`: built
/// only from the existing `WalSink` / `SealedImages` surface. `restore` over
/// it rebuilds the table and the lanes as of that cycle.
struct Through<'a> {
    inner: &'a LanceCycleWriter,
    through: u64,
}

impl WalSink for Through<'_> {
    async fn commit_cycle(
        &mut self,
        _batch: DetachedCycleBatch,
    ) -> Result<CommitOutcome, CommitError> {
        Err(CommitError::Io(WriteFailed(
            "read-only historical view".into(),
        )))
    }
    async fn scan_sealed(&self, after: Option<CycleId>) -> Result<Vec<LandedSlot>, WriteFailed> {
        let all = self.inner.scan_sealed(after).await?;
        Ok(all
            .into_iter()
            .filter(|l| l.cycle.0 <= self.through)
            .collect())
    }
    async fn timeline(&self) -> Result<Vec<FrameMeta>, WriteFailed> {
        let all = self.inner.timeline().await?;
        Ok(all
            .into_iter()
            .filter(|f| f.cycle.0 <= self.through)
            .collect())
    }
}

impl SealedImages for Through<'_> {
    async fn sealed_image(&self, cycle: CycleId) -> Result<BTreeMap<u64, Vec<u8>>, WriteFailed> {
        if cycle.0 > self.through {
            return Err(WriteFailed(format!("cycle {} is past the view", cycle.0)));
        }
        self.inner.sealed_image(cycle).await
    }
}

/// Restores the store as of cycle `D2R_THROUGH` (or the head when unset) in
/// this fresh process, re-derives, and compares with `D2R_KEY` and the
/// scalar oracle over the restored lanes. Reports `restored_last` so a
/// caller can see which version actually answered.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the a* tests"]
async fn phase_pinned() {
    emit("PID", &std::process::id().to_string());
    let key = Key::parse(&env("D2R_KEY").expect("D2R_KEY"));
    let sink = LanceCycleWriter::open(dataset()).await.unwrap();
    let restored = match env("D2R_THROUGH") {
        Some(t) => {
            let view = Through {
                inner: &sink,
                through: t.parse().unwrap(),
            };
            restore(&view, OWNER, VersionClock::new()).await
        }
        None => restore(&sink, OWNER, VersionClock::new()).await,
    };
    let r = match restored {
        Ok(r) => r,
        Err(e) => {
            emit("OUTCOME", &format!("refused:restore:{e:?}"));
            return;
        }
    };
    let t = intake();
    let binding = t.witness().binding.clone();
    let lane = |f: u8| binding.addr(f).unwrap().lane;
    let (a, b) = match (i32s(&r.lanes, lane(F_A)), i32s(&r.lanes, lane(F_B))) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            emit(
                "OUTCOME",
                &format!("refused:{e}:restored_last={}", r.last.0),
            );
            return;
        }
    };
    let k = match r.lanes.get(&(lane(F_K), 0)) {
        Some((OwnedLaneValues::U32(v), _)) => v.clone(),
        _ => panic!("k"),
    };
    let (s, route) = store(false);
    let run = compose(&s, route, r.last.0, &a, &b, &k, false).unwrap();
    emit(
        "OUTCOME",
        &format!(
            "restored_last={}:values={}:matches_key={}:matches_oracle={}",
            r.last.0,
            run.values
                .iter()
                .map(|(f, x)| format!("{f}/{x}"))
                .collect::<Vec<_>>()
                .join(","),
            run.values == key.values,
            run.values == oracle(&a, &b)
        ),
    );
}

fn pinned(dir: &PathBuf, key: &str, through: Option<&str>) -> String {
    let mut extra = vec![("D2R_KEY", key)];
    if let Some(t) = through {
        extra.push(("D2R_THROUGH", t));
    }
    let (ok, body) = spawn_raw("phase_pinned", dir, &extra);
    assert!(ok, "{body}");
    let i = body.find("OUTCOME=").unwrap() + 8;
    body[i..].split_whitespace().next().unwrap().to_string()
}

/// A1 (G1). FAILS IF: the existing sealed-image surface cannot rebuild the
/// lanes as of version 1 after version 2 landed, in a fresh process.
#[test]
fn a1_historical_source_is_resolvable_from_existing_primitives() {
    let dir = workdir("a1");
    let w1 = spawn("phase_write", &dir, &[]);
    let _w2 = spawn("phase_extend", &dir, &[]);
    let at_v1 = pinned(&dir, &w1.body, Some("1"));
    println!("A1 v1 through a view ending at cycle 1: {at_v1}");
    assert_eq!(
        at_v1,
        "restored_last=1:values=4/636,5/319:matches_key=true:matches_oracle=true"
    );
    let at_head = pinned(&dir, &w1.body, None);
    println!("A1 v1 key against the head: {at_head}");
    assert!(at_head.starts_with("restored_last=2:"), "{at_head}");
    assert!(at_head.contains("matches_key=false"), "{at_head}");
}

/// A2 (G2). FAILS IF: a pin to a version the store never sealed is refused by
/// the existing primitives. Records that it is not: `restore` answers with
/// the newest version at or below the pin, and only the caller can notice.
#[test]
fn a2_pin_past_the_head_is_answered_by_an_older_version() {
    let dir = workdir("a2");
    let w1 = spawn("phase_write", &dir, &[]);
    let _w2 = spawn("phase_extend", &dir, &[]);
    let past = pinned(&dir, &w1.body, Some("5"));
    println!("A2 pin at 5 (never sealed): {past}");
    // No refusal: version 2 answers a request for version 5.
    assert!(past.starts_with("restored_last=2:"), "{past}");
}

/// Deletes the image rows of lane `field`, tile 0, written in `cycle`: what a
/// retention policy or a compaction that discards history would do. Probe
/// dataset only.
async fn discard_lane_rows(path: &std::path::Path, field: u8, cycle: u64) -> usize {
    let t = intake();
    let lane = u64::from(t.witness().binding.addr(field).unwrap().lane);
    let lo = LANE_ROW | (lane << 40);
    let hi = lo | 8; // tile 0, parts 0..=7
    let mut ds = lance::dataset::Dataset::open(path.to_str().unwrap())
        .await
        .unwrap();
    let before = ds.count_rows(None).await.unwrap();
    ds.delete(&format!(
        "kind = 2 AND cycle = {cycle} AND row >= {lo} AND row < {hi}"
    ))
    .await
    .unwrap();
    let after = ds.count_rows(None).await.unwrap();
    before - after
}

/// A3 (source identity vs physical availability). FAILS IF: after version 2's
/// rows of lane `b` are discarded, the version-2 key is either refused or
/// still re-derives correctly. Records what happens: the replay still reports
/// version 2 (its marker survives) and lane `b` silently falls back to
/// version 1's values.
#[test]
fn a3_discarded_source_rows_resolve_older_data_silently() {
    let dir = workdir("a3");
    let _w1 = spawn("phase_write", &dir, &[]);
    let w2 = spawn("phase_extend", &dir, &[]);
    let before = pinned(&dir, &w2.body, None);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let removed = rt.block_on(discard_lane_rows(&dir.join("m1.lance"), F_B, 2));
    let after = pinned(&dir, &w2.body, None);
    println!("A3 v2 key before discard: {before}");
    println!("A3 removed {removed} image rows of lane b, cycle 2");
    println!("A3 v2 key after discard: {after}");
    assert!(before.contains("matches_key=true"), "{before}");
    assert!(removed > 0, "the fixture must discard rows");
    assert!(after.starts_with("restored_last=2:"), "{after}");
    assert!(
        after.contains("values=4/636,5/319"),
        "v1's b answered: {after}"
    );
    assert!(after.contains("matches_key=false"), "{after}");
}

/// Removes old Lance versions (manifests and transaction files) and then
/// compacts the fragments: the two physical maintenance actions Lance has.
/// Probe dataset only.
async fn clean_and_compact(path: &std::path::Path, versions: Vec<u64>) -> (u64, usize) {
    let mut ds = lance::dataset::Dataset::open(path.to_str().unwrap())
        .await
        .unwrap();
    let policy = lance::dataset::cleanup::CleanupPolicyBuilder::default()
        .versions(versions)
        .unwrap()
        .build();
    let removed = ds.cleanup_with_policy(policy).await.unwrap().old_versions;
    let m = lance::dataset::optimize::compact_files(
        &mut ds,
        lance::dataset::optimize::CompactionOptions::default(),
        None,
    )
    .await
    .unwrap();
    (removed, m.fragments_removed)
}

/// A4 (physical residency vs historical resolvability). FAILS IF removing
/// old Lance versions and compacting the fragments changes what a bounded
/// restore through cycle 1 resolves. The cycle store keeps every cycle's
/// rows at the head, so history does not live in old manifests.
#[test]
fn a4_version_cleanup_and_compaction_do_not_change_a_bounded_restore() {
    let dir = workdir("a4");
    let w1 = spawn("phase_write", &dir, &[]);
    let w2 = spawn("phase_extend", &dir, &[]);
    let before = pinned(&dir, &w1.body, Some("1"));
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (removed, compacted) = rt.block_on(clean_and_compact(&dir.join("m1.lance"), vec![1]));
    let after_v1 = pinned(&dir, &w1.body, Some("1"));
    let after_v2 = pinned(&dir, &w2.body, None);
    println!("A4 removed {removed} old versions, compacted {compacted} fragments");
    println!("A4 v1 through 1 before: {before}");
    println!("A4 v1 through 1 after:  {after_v1}");
    println!("A4 v2 at head after:    {after_v2}");
    assert!(removed > 0, "the fixture must remove a version");
    assert_eq!(before, after_v1);
    assert!(after_v1.contains("matches_key=true"), "{after_v1}");
    assert!(after_v2.contains("matches_key=true"), "{after_v2}");
}

/// Artifact casts for one cycle: `n` rows of owner 42, payload byte `fill`.
fn casts(cycle: u64, n: u64, fill: u8) -> Vec<SweepSlot> {
    (0..n)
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
        casts(cycle, 2, fill),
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
        }) => {
            format!("Reconciled(head{},c{})", current_head.0, cycle.0)
        }
        Ok(CommitOutcome::NoChange { head }) => format!("NoChange(head{})", head.0),
        Err(CommitError::HashConflict { cycle, .. }) => format!("HashConflict(c{})", cycle.0),
        Err(CommitError::Fenced { current_head }) => format!("Fenced(head{})", current_head.0),
        Err(e) => format!("Err({e})").chars().take(80).collect(),
    }
}

/// B1 phases. `D2R_STEP=commit`: commit batch X (cycle 1 on base 0) and exit.
/// `D2R_STEP=redeliver`, in a fresh process: re-submit the identical frozen
/// X, a conflicting X' (same cycle, other content), a new cycle on the stale
/// base 0, and the same new cycle on the current head.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the b* tests"]
async fn phase_wal() {
    emit("PID", &std::process::id().to_string());
    let mut w = LanceCycleWriter::open(dataset()).await.unwrap();
    match env("D2R_STEP").as_deref() {
        Some("commit") => {
            let r = w.commit_cycle(frozen(1, 0, 0xA1)).await;
            emit("WAL", &format!("first={}", outcome(&r)));
        }
        Some("redeliver") => {
            let head = w.head().0;
            let same = w.commit_cycle(frozen(1, 0, 0xA1)).await;
            let after_same = w.head().0;
            let conflict = w.commit_cycle(frozen(1, 0, 0xB2)).await;
            let stale = w.commit_cycle(frozen(2, 0, 0xC3)).await;
            let current = w.commit_cycle(frozen(2, w.head().0, 0xC3)).await;
            emit(
                "WAL",
                &format!(
                    "head={head};same={};head_after_same={after_same};conflict={};stale={};current={}",
                    outcome(&same),
                    outcome(&conflict),
                    outcome(&stale),
                    outcome(&current)
                ),
            );
        }
        other => panic!("D2R_STEP {other:?}"),
    }
}

fn wal(dir: &PathBuf, step: &str) -> String {
    let (ok, body) = spawn_raw("phase_wal", dir, &[("D2R_STEP", step)]);
    assert!(ok, "{body}");
    let i = body.find("WAL=").unwrap() + 4;
    body[i..].split_whitespace().next().unwrap().to_string()
}

/// B1 (G4, the identity states the WAL already holds). FAILS IF, in a fresh
/// process after the first commit: the identical frozen batch is appended
/// again, a conflicting batch under the same cycle is accepted, a new cycle on
/// a stale base is appended, or the same cycle on the current head is refused.
#[test]
fn b1_wal_identity_distinguishes_committed_conflicting_and_stale() {
    let dir = workdir("b1");
    let first = wal(&dir, "commit");
    let again = wal(&dir, "redeliver");
    println!("B1 process 1: {first}");
    println!("B1 process 2: {again}");
    assert_eq!(first, "first=Committed(v1,c1)");
    assert_eq!(
        again,
        "head=1;same=Reconciled(head1,c1);head_after_same=1;conflict=HashConflict(c1);\
         stale=Fenced(head1);current=Committed(v2,c2)"
    );
}

/// B3 phases. `D2R_STEP=stale-a`: open the writer, hold until the
/// supervisor writes a line, then offer cycle 2 on the head seen at open.
/// `D2R_STEP=stale-b`: open, seal cycle 2 on the current head, exit.
/// `D2R_STEP=timeline`: report the head and every cycle-2 frame.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the b* tests"]
async fn phase_stale() {
    emit("PID", &std::process::id().to_string());
    let mut w = LanceCycleWriter::open(dataset()).await.unwrap();
    match env("D2R_STEP").as_deref() {
        Some("stale-a") => {
            let base = w.head().0;
            emit("HOLD", &format!("opened-at-{base}"));
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line).unwrap();
            let r = w.commit_cycle(frozen(2, base, 0x33)).await;
            emit("WAL", &format!("a={}", outcome(&r)));
        }
        Some("stale-b") => {
            let base = w.head().0;
            let r = w.commit_cycle(frozen(2, base, 0x22)).await;
            emit("WAL", &format!("b={}", outcome(&r)));
        }
        Some("timeline") => {
            let frames = w.timeline().await.unwrap();
            let c2: Vec<String> = frames
                .iter()
                .filter(|f| f.cycle.0 == 2)
                .map(|f| format!("{:016x}@base{}", f.batch_hash, f.base_version.0))
                .collect();
            let again = w.commit_cycle(frozen(2, 1, 0x22)).await;
            emit(
                "WAL",
                &format!(
                    "head={};cycle2={};redeliver_b={}",
                    w.head().0,
                    c2.join(","),
                    outcome(&again)
                ),
            );
        }
        other => panic!("D2R_STEP {other:?}"),
    }
}

/// B3 (stale worker, two real processes). Worker A opens the store and is
/// held; worker B opens, seals cycle 2 and exits; A is released and offers a
/// DIFFERENT cycle 2 on the head it saw at open. This is a GAP WITNESS: it
/// pins that the stale offer is appended (two cycle-2 frames on one base),
/// because the fence compares against the head cached at open and the
/// in-process owner guard does not reach another process. It goes red the
/// day a cross-process fence refuses A, which is the D3 acceptance gate.
#[test]
fn b3_stale_worker_in_another_process_is_not_fenced() {
    use std::io::Write;
    let dir = workdir("b3");
    assert_eq!(wal(&dir, "commit"), "first=Committed(v1,c1)");
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args([
        "--ignored",
        "--exact",
        "phase_stale",
        "--nocapture",
        "--test-threads=1",
    ])
    .env("D2R_DATASET", dir.join("m1.lance"))
    .env("D2R_STEP", "stale-a")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let mut a = c.spawn().unwrap();
    let mut a_in = a.stdin.take().unwrap();
    let mut a_out = std::io::BufReader::new(a.stdout.take().unwrap());
    let mut seen = String::new();
    loop {
        let mut line = String::new();
        assert!(
            a_out.read_line(&mut line).unwrap() > 0,
            "A exited early: {seen}"
        );
        seen.push_str(&line);
        if line.contains("@@HOLD=") {
            break;
        }
    }
    let (ok, b) = spawn_raw("phase_stale", &dir, &[("D2R_STEP", "stale-b")]);
    assert!(ok, "{b}");
    writeln!(a_in, "go").unwrap();
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut a_out, &mut rest).unwrap();
    let status = a.wait().unwrap();
    let a_wal = rest
        .split("@@")
        .find(|s| s.starts_with("WAL="))
        .unwrap_or("WAL=<none>")
        .to_string();
    let (ok, t) = spawn_raw("phase_stale", &dir, &[("D2R_STEP", "timeline")]);
    assert!(ok, "{t}");
    let tl = t
        .split_whitespace()
        .find(|s| s.starts_with("WAL="))
        .unwrap()
        .to_string();
    println!("B3 A held after open: {}", seen.trim());
    println!("B3 B: {b}");
    println!("B3 A released: {a_wal} (exit {status:?})");
    println!("B3 store: {tl}");
    // Pinned after observation; see docs/d2r/09 §B.
    assert!(status.success());
    assert!(b.contains("b=Committed(v2,c2)"), "{b}");
    assert_eq!(a_wal, "WAL=a=Committed(v3,c2)");
    let frames = tl
        .split(";cycle2=")
        .nth(1)
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert_eq!(frames.split(',').count(), 2, "{tl}");
    assert!(tl.starts_with("WAL=head=3;"), "{tl}");
}
