//! D2-R11 §6–§7: the commit point, placed deterministically.
//!
//! A worker appends one batch to a probe dataset through a pass-through
//! object-store wrapper (`lance_io::object_store::WrappingObjectStore`, the
//! hook Lance itself offers through `ObjectStoreParams::object_store_wrapper`).
//! The wrapper records every store operation of the commit and, when asked,
//! blocks the worker inside the store call that publishes the manifest:
//! immediately before it, or immediately after it returns. The supervisor
//! waits for the worker's hold line and then sends SIGKILL. Nothing is timed:
//! the fault sits at a named store call, not after a sleep.
//!
//! What this witnesses is the commit point of a Lance append on the local
//! filesystem store, and the store primitives it relies on. It does not go
//! through `LanceCycleWriter`; the writer commits through the same Lance
//! commit path, so the point it places is the point that writer depends on,
//! but no hook was added to the writer.

use std::fmt;
use std::io::{BufRead, Read};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use arrow_array::{RecordBatch, UInt64Array, UInt8Array};
use arrow_schema::{DataType, Field, Schema};
use async_trait::async_trait;
use futures::stream::BoxStream;
use futures::TryStreamExt;
use lance::dataset::{InsertBuilder, WriteMode, WriteParams};
use lance::Dataset;
use lance_io::object_store::{ObjectStoreParams, WrappingObjectStore};
use object_store::path::Path as OsPath;
use object_store::{
    CopyOptions, GetOptions, GetResult, ListResult, MultipartUpload, ObjectMeta, ObjectStore,
    PutMultipartOptions, PutOptions, PutPayload, PutResult, RenameOptions,
};

fn emit(tag: &str, body: &str) {
    println!("@@{tag}={body}@@");
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Blocks this thread on stdin, which the supervisor holds open and never
/// writes; the supervisor kills the process here.
fn hold(point: &str) {
    emit("HOLD", point);
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    panic!("expected to be killed at {point}");
}

fn batch(cycle: u64, fill: u8) -> RecordBatch {
    let schema = Arc::new(Schema::new(vec![
        Field::new("cycle", DataType::UInt64, false),
        Field::new("fill", DataType::UInt8, false),
    ]));
    RecordBatch::try_new(
        schema,
        vec![
            Arc::new(UInt64Array::from(vec![cycle; 2])),
            Arc::new(UInt8Array::from(vec![fill; 2])),
        ],
    )
    .unwrap()
}

/// The directory class of a store path: `data`, `_versions`, `_transactions`,
/// or `other`. Only the class is logged, so the log is the same on every run.
fn class(p: &OsPath) -> &'static str {
    let s = p.as_ref();
    // The version hint is advisory, written after the manifest; it is not the
    // manifest publication.
    if s.ends_with("latest_version_hint.json") {
        return "hint";
    }
    for c in [
        "_versions",
        "_transactions",
        "data",
        "_deletions",
        "_indices",
    ] {
        if s.split('/').any(|seg| seg == c) {
            return c;
        }
    }
    "other"
}

#[derive(Debug)]
struct Gate {
    log: Arc<Mutex<Vec<String>>>,
    hold: Option<String>,
}

impl WrappingObjectStore for Gate {
    fn wrap(&self, _prefix: &str, inner: Arc<dyn ObjectStore>) -> Arc<dyn ObjectStore> {
        Arc::new(GateStore {
            inner,
            log: self.log.clone(),
            hold: self.hold.clone(),
        })
    }

    // Listing is passed through unchanged; only writes are recorded.
    fn wrap_paginated(
        &self,
        _prefix: &str,
        original: Arc<dyn object_store::list::PaginatedListStore>,
    ) -> Option<Arc<dyn object_store::list::PaginatedListStore>> {
        Some(original)
    }
}

#[derive(Debug)]
struct GateStore {
    inner: Arc<dyn ObjectStore>,
    log: Arc<Mutex<Vec<String>>>,
    hold: Option<String>,
}

impl fmt::Display for GateStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Gate({})", self.inner)
    }
}

impl GateStore {
    fn note(&self, s: String) {
        self.log.lock().unwrap().push(s);
    }
    /// The manifest publication: a put into `_versions`.
    fn manifest(&self, p: &OsPath) -> bool {
        class(p) == "_versions"
    }
}

#[async_trait]
impl ObjectStore for GateStore {
    async fn put_opts(
        &self,
        location: &OsPath,
        payload: PutPayload,
        opts: PutOptions,
    ) -> object_store::Result<PutResult> {
        let mode = format!("{:?}", opts.mode);
        let mode = mode.split('(').next().unwrap_or("?").to_string();
        let m = self.manifest(location);
        if m && self.hold.as_deref() == Some("before-manifest") {
            self.note(format!("put:{mode}:{}", class(location)));
            emit("OPS", &self.log.lock().unwrap().join(","));
            hold("before-manifest");
        }
        let r = self.inner.put_opts(location, payload, opts).await;
        let outcome = if r.is_ok() { "ok" } else { "err" };
        if !(m && self.hold.as_deref() == Some("before-manifest")) {
            self.note(format!("put:{mode}:{}:{outcome}", class(location)));
        }
        if m && r.is_ok() && self.hold.as_deref() == Some("after-manifest") {
            emit("OPS", &self.log.lock().unwrap().join(","));
            hold("after-manifest");
        }
        r
    }

    async fn put_multipart_opts(
        &self,
        location: &OsPath,
        opts: PutMultipartOptions,
    ) -> object_store::Result<Box<dyn MultipartUpload>> {
        self.note(format!("multipart:{}", class(location)));
        self.inner.put_multipart_opts(location, opts).await
    }

    async fn get_opts(
        &self,
        location: &OsPath,
        options: GetOptions,
    ) -> object_store::Result<GetResult> {
        self.inner.get_opts(location, options).await
    }

    async fn get_ranges(
        &self,
        location: &OsPath,
        ranges: &[Range<u64>],
    ) -> object_store::Result<Vec<bytes::Bytes>> {
        self.inner.get_ranges(location, ranges).await
    }

    fn delete_stream(
        &self,
        locations: BoxStream<'static, object_store::Result<OsPath>>,
    ) -> BoxStream<'static, object_store::Result<OsPath>> {
        self.note("delete".into());
        self.inner.delete_stream(locations)
    }

    fn list(
        &self,
        prefix: Option<&OsPath>,
    ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.inner.list(prefix)
    }

    fn list_with_offset(
        &self,
        prefix: Option<&OsPath>,
        offset: &OsPath,
    ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.inner.list_with_offset(prefix, offset)
    }

    async fn list_with_delimiter(
        &self,
        prefix: Option<&OsPath>,
    ) -> object_store::Result<ListResult> {
        self.inner.list_with_delimiter(prefix).await
    }

    async fn copy_opts(
        &self,
        from: &OsPath,
        to: &OsPath,
        options: CopyOptions,
    ) -> object_store::Result<()> {
        self.note(format!("copy:{:?}:{}", options.mode, class(to)));
        self.inner.copy_opts(from, to, options).await
    }

    async fn rename_opts(
        &self,
        from: &OsPath,
        to: &OsPath,
        options: RenameOptions,
    ) -> object_store::Result<()> {
        let m = self.manifest(to);
        if m && self.hold.as_deref() == Some("before-manifest") {
            self.note(format!("rename:{}", class(to)));
            emit("OPS", &self.log.lock().unwrap().join(","));
            hold("before-manifest");
        }
        let r = self.inner.rename_opts(from, to, options).await;
        self.note(format!(
            "rename:{}:{}",
            class(to),
            if r.is_ok() { "ok" } else { "err" }
        ));
        if m && r.is_ok() && self.hold.as_deref() == Some("after-manifest") {
            emit("OPS", &self.log.lock().unwrap().join(","));
            hold("after-manifest");
        }
        r
    }
}

fn dataset() -> String {
    env("D2R_DATASET").expect("D2R_DATASET")
}

/// Appends `(cycle, fill)` through the gate. `D2R_SEED=1` creates the dataset
/// with cycle 1 instead. `D2R_HOLD` names the hold point, if any.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the c* tests"]
async fn phase_append() {
    let path = dataset();
    let log = Arc::new(Mutex::new(Vec::new()));
    let gate = Arc::new(Gate {
        log: log.clone(),
        hold: env("D2R_HOLD"),
    });
    let seed = env("D2R_SEED").is_some();
    let params = WriteParams {
        mode: if seed {
            WriteMode::Create
        } else {
            WriteMode::Append
        },
        store_params: Some(ObjectStoreParams {
            object_store_wrapper: Some(gate),
            ..Default::default()
        }),
        ..Default::default()
    };
    let ds = InsertBuilder::new(path.as_str())
        .with_params(&params)
        .execute(vec![batch(
            if seed { 1 } else { 2 },
            if seed { 0x11 } else { 0x22 },
        )])
        .await
        .unwrap();
    emit("OPS", &log.lock().unwrap().join(","));
    emit("DONE", &format!("v{}", ds.version().version));
}

/// Reports the head version, the cycles at the head, and the file count per
/// directory class, opened without the gate.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the c* tests"]
async fn phase_look() {
    let path = dataset();
    let ds = Dataset::open(&path).await.unwrap();
    let batches: Vec<RecordBatch> = ds
        .scan()
        .try_into_stream()
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    let mut cycles: Vec<u64> = batches
        .iter()
        .flat_map(|b| {
            let c = b.column(0).as_any().downcast_ref::<UInt64Array>().unwrap();
            c.values().to_vec()
        })
        .collect();
    cycles.sort_unstable();
    cycles.dedup();
    emit(
        "LOOK",
        &format!(
            "head=v{};cycles={cycles:?};{}",
            ds.version().version,
            files(Path::new(&path))
        ),
    );
}

/// `data=N,_transactions=N,_versions=N`: regular files under each directory.
fn files(root: &Path) -> String {
    ["data", "_transactions", "_versions"]
        .iter()
        .map(|d| {
            let n = std::fs::read_dir(root.join(d))
                .map(|it| {
                    it.filter(|e| e.as_ref().map(|e| e.path().is_file()).unwrap_or(false))
                        .count()
                })
                .unwrap_or(0);
            format!("{d}={n}")
        })
        .collect::<Vec<_>>()
        .join(",")
}

// ── supervisor ──

fn cmd(phase: &str, dir: &Path, extra: &[(&str, &str)]) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args([
        "--ignored",
        "--exact",
        phase,
        "--nocapture",
        "--test-threads=1",
    ])
    .env("D2R_DATASET", dir.join("c.lance"));
    for (k, v) in extra {
        c.env(k, v);
    }
    c
}

fn mark(out: &str, tag: &str) -> String {
    let i = out
        .find(&format!("@@{tag}="))
        .unwrap_or_else(|| panic!("no {tag} in\n{out}"))
        + tag.len()
        + 3;
    out[i..i + out[i..].find("@@").unwrap()].to_string()
}

fn once(dir: &Path, phase: &str, tag: &str, extra: &[(&str, &str)]) -> String {
    let out = cmd(phase, dir, extra).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{phase}:\n{s}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    mark(&s, tag)
}

/// Runs the append to its hold point, then SIGKILLs it. Returns the hold
/// point and the operations recorded up to it.
fn kill_at(dir: &Path, point: &str) -> (String, String) {
    use std::os::unix::process::ExitStatusExt;
    let mut child = cmd("phase_append", dir, &[("D2R_HOLD", point)])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut seen = String::new();
    loop {
        let mut line = String::new();
        assert!(out.read_line(&mut line).unwrap() > 0, "exited: {seen}");
        seen.push_str(&line);
        if line.contains("@@HOLD=") {
            break;
        }
    }
    child.kill().unwrap();
    let status = child.wait().unwrap();
    let mut rest = String::new();
    let _ = out.read_to_string(&mut rest);
    drop(stdin);
    assert_eq!(status.signal(), Some(9));
    (mark(&seen, "HOLD"), mark(&seen, "OPS"))
}

fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn seeded(name: &str) -> PathBuf {
    let dir = workdir(name);
    assert_eq!(
        once(&dir, "phase_append", "DONE", &[("D2R_SEED", "1")]),
        "v1"
    );
    dir
}

/// C0. The store operations of one uninterrupted append, in order. FAILS IF:
/// the manifest is not published by exactly one conditional (`Create`) put
/// into `_versions`, or anything but the advisory version hint is written
/// after it.
#[test]
fn c0_one_append_publishes_by_one_conditional_manifest_put() {
    let dir = seeded("c0");
    let out = cmd("phase_append", &dir, &[]).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{s}");
    let ops = mark(&s, "OPS");
    println!("C0 ops: {ops}");
    println!("C0 done: {}", mark(&s, "DONE"));
    let ops: Vec<&str> = ops.split(',').collect();
    let manifests: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, o)| o.contains("_versions"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(manifests.len(), 1, "{ops:?}");
    assert_eq!(ops[manifests[0]], "put:Create:_versions:ok", "{ops:?}");
    assert!(
        ops[manifests[0] + 1..].iter().all(|o| o.contains(":hint:")),
        "a write after the manifest: {ops:?}"
    );
}

/// C1. Killed inside the manifest store call, before it runs. FAILS IF: a
/// fresh process sees the cycle, or the head moved. The data and transaction
/// files the worker wrote before the hold stay behind, unreferenced.
#[test]
fn c1_kill_before_the_manifest_put_commits_nothing() {
    let dir = seeded("c1");
    let before = once(&dir, "phase_look", "LOOK", &[]);
    let (point, ops) = kill_at(&dir, "before-manifest");
    let after = once(&dir, "phase_look", "LOOK", &[]);
    println!("C1 before: {before}\nC1 killed at {point} after ops: {ops}\nC1 after: {after}");
    assert!(after.starts_with("head=v1;cycles=[1];"), "{after}");
    assert!(ops.ends_with("put:Create:_versions"), "{ops}");
}

/// C2. Killed right after the manifest store call returned, before the
/// worker saw the result. FAILS IF: a fresh process does not see the cycle at
/// the next version: the manifest put alone is the commit.
#[test]
fn c2_kill_after_the_manifest_put_has_committed() {
    let dir = seeded("c2");
    let (point, ops) = kill_at(&dir, "after-manifest");
    let after = once(&dir, "phase_look", "LOOK", &[]);
    println!("C2 killed at {point} after ops: {ops}\nC2 after: {after}");
    assert!(after.starts_with("head=v2;cycles=[1, 2];"), "{after}");
}
