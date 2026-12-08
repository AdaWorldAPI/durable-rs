//! F29, F31, F36 (docs/d2r/04-falsifiers.md): the z8run `graph-flow` node and
//! z8run-lance's handle registry. Same convention as tests/gate.rs: a
//! falsifier test asserts what the code does today, and passes while the
//! defect is present. Each has a paired control.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use graph_flow::{
    Context, GraphBuilder, InMemorySessionStorage, NextAction, Session, SessionStorage, Task,
    TaskResult,
};
use graph_flow_lance::z8run::factory;
use graph_flow_lance::GraphFlowHost;
use lance_graph_report::{
    AbiBatch, Column, LaneData, PlannerPolicy, ReportPlan, SourceId, SourceRef,
};
use serde_json::{json, Value};
use uuid::Uuid;
use z8run_core::engine::NodeExecutorFactory;
use z8run_core::FlowMessage;
use z8run_lance::{Envelope, LanceRegistry, Role};

// ── shared ──

/// Session storage that counts saves and otherwise delegates to memory.
#[derive(Default)]
struct CountingStorage {
    inner: InMemorySessionStorage,
    saves: AtomicUsize,
}
#[async_trait]
impl SessionStorage for CountingStorage {
    async fn save(&self, session: Session) -> graph_flow::Result<()> {
        self.saves.fetch_add(1, Ordering::SeqCst);
        self.inner.save(session).await
    }
    async fn get(&self, id: &str) -> graph_flow::Result<Option<Session>> {
        self.inner.get(id).await
    }
    async fn delete(&self, id: &str) -> graph_flow::Result<()> {
        self.inner.delete(id).await
    }
}

/// A step that records it ran, then either continues or "crashes" (returns
/// an error, which aborts the node's run the way a killed process would).
struct Step {
    id: &'static str,
    crash: bool,
    ran: Arc<AtomicUsize>,
}
#[async_trait]
impl Task for Step {
    fn id(&self) -> &str {
        self.id
    }
    async fn run(&self, ctx: Context) -> graph_flow::Result<TaskResult> {
        self.ran.fetch_add(1, Ordering::SeqCst);
        ctx.set(format!("{}_done", self.id), true).await;
        if self.crash {
            return Err(graph_flow::GraphError::TaskExecutionFailed(format!(
                "{} crashed",
                self.id
            )));
        }
        Ok(TaskResult::new(None, NextAction::Continue))
    }
}

/// Waits for `decision`, consumes it, then continues (or ends).
struct Wait {
    id: &'static str,
    last: bool,
}
#[async_trait]
impl Task for Wait {
    fn id(&self) -> &str {
        self.id
    }
    async fn run(&self, ctx: Context) -> graph_flow::Result<TaskResult> {
        match ctx.remove("decision").await {
            None => Ok(TaskResult::new(None, NextAction::WaitForInput)),
            Some(_) => {
                ctx.set(format!("{}_satisfied", self.id), true).await;
                Ok(TaskResult::new(
                    None,
                    if self.last { NextAction::End } else { NextAction::Continue },
                ))
            }
        }
    }
}

fn start_msg() -> FlowMessage {
    let env = Envelope {
        role: Role::Plan,
        handle: 1,
        generation: 1,
        source: SourceId(5),
    };
    FlowMessage::new(Uuid::now_v7(), "out", env.to_json(), Uuid::now_v7())
}

// ── F29: crash after admission, before the first persisted pause ──

async fn f29_run(crash_at_step3: bool) -> (usize, usize, Arc<CountingStorage>) {
    let ran = Arc::new(AtomicUsize::new(0));
    let s = |id, crash| -> Arc<dyn Task> {
        Arc::new(Step {
            id,
            crash,
            ran: Arc::clone(&ran),
        })
    };
    let graph = GraphBuilder::new("g")
        .add_task(s("s1", false))
        .add_task(s("s2", false))
        .add_task(s("s3", crash_at_step3))
        .add_task(Arc::new(Wait { id: "w", last: true }))
        .add_edge("s1", "s2")
        .add_edge("s2", "s3")
        .add_edge("s3", "w")
        .set_start_task("s1")
        .build();
    let storage = Arc::new(CountingStorage::default());
    let host = Arc::new(
        GraphFlowHost::new(storage.clone() as Arc<dyn SessionStorage>)
            .with_graph("g", Arc::new(graph)),
    );
    let node = factory(&host).create(json!({ "graph": "g" })).await.unwrap();
    let out = node.process(start_msg()).await;
    let ran_steps = ran.load(Ordering::SeqCst);
    let saves = storage.saves.load(Ordering::SeqCst);
    println!(
        "F29 crash={crash_at_step3}: steps ran {ran_steps}, saves {saves}, node result ok={}",
        out.is_ok()
    );
    (ran_steps, saves, storage)
}

#[tokio::test]
async fn f29_progress_before_first_wait_is_not_persisted() {
    let (ran, saves, _) = f29_run(true).await;
    assert_eq!(ran, 3, "s1, s2 ran and s3 started before the crash");
    assert_eq!(saves, 0, "F29 fires: nothing was persisted for two completed steps");
}

#[tokio::test]
async fn f29_control_run_reaching_wait_is_saved() {
    let (ran, saves, _) = f29_run(false).await;
    assert_eq!(ran, 3);
    assert_eq!(saves, 1, "the session is saved exactly at WaitingForInput");
}

// ── F36: resume without wait correlation ──

async fn f36_setup() -> (Box<dyn z8run_core::engine::NodeExecutor>, Arc<CountingStorage>, Value) {
    let graph = GraphBuilder::new("g")
        .add_task(Arc::new(Wait { id: "w1", last: false }))
        .add_task(Arc::new(Wait { id: "w2", last: true }))
        .add_edge("w1", "w2")
        .set_start_task("w1")
        .build();
    let storage = Arc::new(CountingStorage::default());
    let host = Arc::new(
        GraphFlowHost::new(storage.clone() as Arc<dyn SessionStorage>)
            .with_graph("g", Arc::new(graph)),
    );
    let node = factory(&host).create(json!({ "graph": "g" })).await.unwrap();
    let out = node.process(start_msg()).await.unwrap();
    assert_eq!(out[0].source_port, "waiting");
    (node, storage, out[0].payload.clone())
}

fn resume(handle: &Value) -> FlowMessage {
    let mut p = handle.clone();
    // The resume R as an approval step would send it. Note: the handle's
    // `task` field names the wait the session was in when R was minted.
    p["input"] = json!({ "decision": "approve" });
    FlowMessage::new(Uuid::now_v7(), "out", p, Uuid::now_v7())
}

#[tokio::test]
async fn f36_duplicate_resume_satisfies_the_next_wait() {
    let (node, _storage, handle) = f36_setup().await;
    println!("F36 handle at W1: {handle}");
    let r = resume(&handle);
    let first = node.process(r.clone()).await.unwrap();
    println!("F36 after first R: port {}, payload {}", first[0].source_port, first[0].payload);
    assert_eq!(first[0].source_port, "waiting", "advanced to W2");
    let second = node.process(r).await;
    let port = second.as_ref().map(|m| m[0].source_port.clone());
    println!("F36 after duplicate R: {port:?}");
    assert_eq!(
        port.ok().as_deref(),
        Some("output"),
        "F36 fires: the byte-identical R minted at W1 completed W2"
    );
}

#[tokio::test]
async fn f36_control_single_resume_stops_at_w2() {
    let (node, storage, handle) = f36_setup().await;
    let first = node.process(resume(&handle)).await.unwrap();
    assert_eq!(first[0].source_port, "waiting");
    assert_eq!(first[0].payload["task"], "w2");
    let id = handle["session"].as_str().unwrap();
    let s = storage.get(id).await.unwrap().expect("still paused");
    assert_eq!(s.current_task_id, "w2");
    assert_eq!(s.context.get::<bool>("w2_satisfied").await, None);
}

// ── F31: handle aliasing after restart ──

fn batch(source: u32, generation: u32) -> AbiBatch {
    AbiBatch::new(SourceId(source), generation, 4)
        .with_column(Column::value(
            lance_graph_report::FieldId(3),
            LaneData::I32(vec![1, 2, 3, 4].into()),
        ))
        .unwrap()
}

fn plan_over(source: u32, generation: u32) -> ReportPlan {
    ReportPlan::over(SourceRef {
        id: SourceId(source),
        generation,
    })
}

#[test]
fn f31_stored_handle_resolves_to_another_plan_after_restart() {
    // Process A: mint a plan over source 5 and persist its envelope.
    let a = LanceRegistry::new(PlannerPolicy::default());
    a.publish("five", batch(5, 1)).unwrap();
    let stored = a.put_plan(plan_over(5, 1)).unwrap().to_json();
    drop(a);

    // Process B ("restart"): same source republished at the same generation;
    // a different plan (over source 6) is minted first and takes handle 1.
    let b = LanceRegistry::new(PlannerPolicy::default());
    b.publish("five", batch(5, 1)).unwrap();
    b.publish("six", batch(6, 1)).unwrap();
    let other = b.put_plan(plan_over(6, 1)).unwrap();

    let env = Envelope::from_json(&stored).unwrap();
    let got = b.plan(&env);
    println!(
        "F31 stored {stored}; restart minted handle {} first; resolve -> {:?}",
        other.handle,
        got.as_ref().map(|p| p.source.id)
    );
    let got = got.expect("F31 fires: the stored handle resolved");
    assert_eq!(env.source, SourceId(5));
    assert_eq!(got.source.id, SourceId(6), "F31 fires: handle for source 5 gave source 6's plan");
}

#[test]
fn f31_control_republish_at_new_generation_fails_closed() {
    let a = LanceRegistry::new(PlannerPolicy::default());
    a.publish("five", batch(5, 1)).unwrap();
    let env = a.put_plan(plan_over(5, 1)).unwrap();
    a.publish("five", batch(5, 2)).unwrap();
    let r = a.plan(&env);
    println!("F31 control: {:?}", r.as_ref().err());
    assert!(r.is_err());
}
