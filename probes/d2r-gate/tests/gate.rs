//! F21–F27 (docs/d2r/04-falsifiers.md): the action gate and the action-ws daemon.
//!
//! Convention: a falsifier test asserts what the code does today. If the
//! defect the falsifier names is present, the falsifier "fires" and the test
//! passes. Each falsifier has a paired control that must stay silent. A fix to
//! the defect turns the falsifier test red, which is the intended signal.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use graph_flow_action::{dispatch_via, HandlerOutcome};
use graph_flow_action_ogar::daemon::{Auth, Daemon, Route};
use graph_flow_action_ogar::GatedOgarHandler;
use lance_graph_contract::action::{
    ActionAccess, ActionDef, ActionInvocation, ActionState, StateGuard,
};
use lance_graph_contract::canonical_node::NodeGuid;
use lance_graph_contract::kanban::ExecTarget;
use lance_graph_contract::mul::GateDecision;
use lance_graph_contract::rbac::{ActorId, ClassId, ClassRbac, Operation, RoleId};
use ogar_from_schema::action_ws::CapabilityExecutor;
use ogar_from_schema::do_arm::ActionParam;

const CLASS: u32 = 0x0C04_0000;

/// Counts every call that reaches the executor seam.
#[derive(Clone, Default)]
struct Counting {
    calls: Arc<AtomicUsize>,
    last_capability: Arc<std::sync::Mutex<Vec<String>>>,
}
impl Counting {
    fn count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}
impl CapabilityExecutor for Counting {
    fn execute(
        &self,
        capability: &str,
        _bound: &[(String, String)],
    ) -> Result<Vec<(String, String)>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.last_capability
            .lock()
            .unwrap()
            .push(capability.to_owned());
        Ok(vec![("output".to_owned(), "ran".to_owned())])
    }
}

/// "op" holds role R ("operator") with ACT on CLASS; a revocable flag drops it.
/// "clerk" holds the role "clerk", which no grant permits.
struct Rbac {
    revoked: bool,
}
impl ClassRbac for Rbac {
    fn actor_roles(&self, actor: ActorId<'_>) -> &[RoleId] {
        match (actor, self.revoked) {
            ("op", false) => &["operator"],
            ("clerk", _) => &["clerk"],
            _ => &[],
        }
    }
    fn grant_permits(&self, role: RoleId, class: ClassId, op: &Operation<'_>) -> bool {
        role == "operator" && class == CLASS && matches!(op, Operation::Act { .. })
    }
}

const OPERATOR: ActionAccess = ActionAccess::Restricted("operator");

fn def(predicate: &'static str, access: ActionAccess, guard: Option<StateGuard>) -> ActionDef {
    def_on(CLASS, predicate, access, guard)
}

fn def_on(
    object_class: u32,
    predicate: &'static str,
    access: ActionAccess,
    guard: Option<StateGuard>,
) -> ActionDef {
    ActionDef {
        predicate,
        object_class,
        exec: ExecTarget::Native,
        guard,
        access,
        overrides: None,
    }
}

fn pending(predicate: &'static str) -> ActionInvocation {
    ActionInvocation::pending(
        CLASS,
        predicate,
        NodeGuid::new(CLASS, 0, 0, 0, 0, 0),
        1,
        0,
        0,
    )
}

fn dispatch(
    exec: &Counting,
    capability: &str,
    rbac: &Rbac,
    actor: &str,
    d: &ActionDef,
    inv: &mut ActionInvocation,
) -> HandlerOutcome {
    let bound: Vec<(String, String)> = Vec::new();
    let h = GatedOgarHandler::new(exec.clone(), capability, &bound);
    dispatch_via(&h, rbac, actor, &GateDecision::Flow, d, inv, None, 1000)
}

// ── F21: duplicate effect on re-dispatch of a Committed invocation ──

#[test]
fn f21_redispatch_of_committed_runs_executor_again() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let d = def("P", OPERATOR, None);
    let mut inv = pending("P");
    assert_eq!(
        dispatch(&exec, "P", &rbac, "op", &d, &mut inv),
        HandlerOutcome::Done
    );
    assert_eq!(inv.state, ActionState::Committed);
    assert_eq!(
        dispatch(&exec, "P", &rbac, "op", &d, &mut inv),
        HandlerOutcome::Done
    );
    println!(
        "F21 executor count after two dispatches of one invocation: {}",
        exec.count()
    );
    assert_eq!(
        exec.count(),
        2,
        "F21 fires: the second dispatch ran the effect again"
    );
}

#[test]
fn f21_control_fresh_invocation_runs_once() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let d = def("P", OPERATOR, None);
    let mut inv = pending("P");
    let _ = dispatch(&exec, "P", &rbac, "op", &d, &mut inv);
    assert_eq!(exec.count(), 1);
}

// ── F22: def swap on a terminal invocation ──

#[test]
fn f22_terminal_invocation_runs_under_a_different_def() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let p = def("P", OPERATOR, None);
    let q = def("Q", OPERATOR, None);
    let mut inv = pending("P");
    let _ = dispatch(&exec, "P", &rbac, "op", &p, &mut inv);
    assert_eq!(inv.state, ActionState::Committed);
    let before = exec.count();
    let out = dispatch(&exec, "Q", &rbac, "op", &q, &mut inv);
    let caps = exec.last_capability.lock().unwrap().clone();
    println!(
        "F22 outcome {out:?}, executor calls {caps:?}, invocation predicate {}",
        inv.predicate
    );
    assert_eq!(out, HandlerOutcome::Done);
    assert_eq!(exec.count(), before + 1);
    assert_eq!(caps.last().map(String::as_str), Some("Q"));
    assert_eq!(
        inv.predicate, "P",
        "F22 fires: Q's executor ran on P's invocation"
    );
}

#[test]
fn f22_control_pending_invocation_with_wrong_def_is_refused() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let q = def("Q", OPERATOR, None);
    let mut inv = pending("P");
    let out = dispatch(&exec, "Q", &rbac, "op", &q, &mut inv);
    assert_eq!(out, HandlerOutcome::Denied);
    assert_eq!(inv.state, ActionState::Failed);
    assert_eq!(exec.count(), 0);
}

// ── F23: closed by ACTION-GATE (lance-graph #2369) ──
//
// Historical evidence (docs/d2r/07-falsifier-run.md): F23 fired. A def with
// `required_role: None` committed for an actor holding no roles, because
// `None` skipped RBAC. Under ACTION-GATE that behaviour is gone:
//
// - Missing metadata no longer compiles. `ActionDef.access` is a required
//   field of type `ActionAccess { Public, Restricted(role) }` with no
//   `Default`, so a def cannot be built without declaring its access. The
//   contract pins this with compile_fail doctests in `action.rs`; the old
//   `def("P", None, None)` call this falsifier used is a type error.
// - Open access is an explicit, reviewable `ActionAccess::Public`.
// - `Restricted` requires the role to be held AND granted on the class.
//
// The witnesses below replace the firing test. Each refusal also shows the
// executor was never reached. `Committed` is admission, not landing: F30
// below still shows nothing records that the effect completed.

#[test]
fn f23_closed_explicit_public_admits_a_role_less_actor() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let d = def("P", ActionAccess::Public, None);
    let mut inv = pending("P");
    let out = dispatch(&exec, "P", &rbac, "nobody", &d, &mut inv);
    assert_eq!(out, HandlerOutcome::Done);
    assert_eq!(inv.state, ActionState::Committed);
    assert_eq!(exec.count(), 1);
}

#[test]
fn f23_closed_public_is_still_vetoed_by_the_state_guard() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let guard = Some(StateGuard {
        field: "status",
        value: "ready",
    });
    let d = def("P", ActionAccess::Public, guard);
    let mut inv = pending("P");
    let out = dispatch(&exec, "P", &rbac, "nobody", &d, &mut inv);
    assert_eq!(out, HandlerOutcome::Escalated);
    assert_eq!(exec.count(), 0);
}

#[test]
fn f23_closed_restricted_actor_without_roles_is_refused() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let d = def("P", OPERATOR, None);
    let mut inv = pending("P");
    let out = dispatch(&exec, "P", &rbac, "nobody", &d, &mut inv);
    assert_eq!(out, HandlerOutcome::Denied);
    assert_eq!(inv.state, ActionState::Failed);
    assert_eq!(exec.count(), 0);
}

#[test]
fn f23_closed_restricted_role_held_but_not_granted_is_refused() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let d = def("P", ActionAccess::Restricted("clerk"), None);
    let mut inv = pending("P");
    let out = dispatch(&exec, "P", &rbac, "clerk", &d, &mut inv);
    assert_eq!(out, HandlerOutcome::Denied);
    assert_eq!(inv.state, ActionState::Failed);
    assert_eq!(exec.count(), 0);
}

#[test]
fn f23_closed_restricted_empty_role_is_refused() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let d = def("P", ActionAccess::Restricted(""), None);
    let mut inv = pending("P");
    let out = dispatch(&exec, "P", &rbac, "op", &d, &mut inv);
    assert_eq!(out, HandlerOutcome::Denied);
    assert_eq!(exec.count(), 0);
}

#[test]
fn f23_closed_lawful_role_and_grant_commits() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let d = def("P", OPERATOR, None);
    let mut inv = pending("P");
    let out = dispatch(&exec, "P", &rbac, "op", &d, &mut inv);
    assert_eq!(out, HandlerOutcome::Done);
    assert_eq!(inv.state, ActionState::Committed);
    assert_eq!(exec.count(), 1);
}

#[test]
fn f23_closed_grant_on_another_class_is_refused() {
    const OTHER: u32 = 0x0C05_0000;
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let d = def_on(OTHER, "P", OPERATOR, None);
    let mut inv =
        ActionInvocation::pending(OTHER, "P", NodeGuid::new(OTHER, 0, 0, 0, 0, 0), 1, 0, 0);
    let out = dispatch(&exec, "P", &rbac, "op", &d, &mut inv);
    assert_eq!(out, HandlerOutcome::Denied);
    assert_eq!(inv.state, ActionState::Failed);
    assert_eq!(exec.count(), 0);
}

#[test]
fn f23_closed_wrong_action_is_refused() {
    let exec = Counting::default();
    let rbac = Rbac { revoked: false };
    let d = def("Q", OPERATOR, None);
    let mut inv = pending("P");
    let out = dispatch(&exec, "Q", &rbac, "op", &d, &mut inv);
    assert_eq!(out, HandlerOutcome::Denied);
    assert_eq!(inv.state, ActionState::Failed);
    assert_eq!(exec.count(), 0);
}

// ── F27: re-drive after revocation still executes ──

#[test]
fn f27_redrive_after_revocation_reaches_executor() {
    let exec = Counting::default();
    let d = def("P", OPERATOR, None);
    let mut inv = pending("P");
    let _ = dispatch(&exec, "P", &Rbac { revoked: false }, "op", &d, &mut inv);
    assert_eq!(exec.count(), 1);
    let out = dispatch(&exec, "P", &Rbac { revoked: true }, "op", &d, &mut inv);
    println!(
        "F27 outcome after revocation: {out:?}, count {}",
        exec.count()
    );
    assert_eq!(
        exec.count(),
        2,
        "F27 fires: revoked actor's re-drive executed"
    );
}

#[test]
fn f27_control_revoked_actor_on_fresh_invocation_is_refused() {
    let exec = Counting::default();
    let d = def("P", OPERATOR, None);
    let mut inv = pending("P");
    let out = dispatch(&exec, "P", &Rbac { revoked: true }, "op", &d, &mut inv);
    assert_eq!(out, HandlerOutcome::Denied);
    assert_eq!(exec.count(), 0);
}

// ── F24–F26: the action-ws daemon ──

fn route(predicate: &'static str, access: ActionAccess, guard: Option<StateGuard>) -> Route {
    Route {
        action: def(predicate, access, guard),
        signature: vec![ActionParam {
            name: "command".to_owned(),
            mandatory: true,
            default: None,
        }],
    }
}

fn daemon(exec: &Counting, actor: &str) -> Daemon<Rbac, Counting> {
    Daemon::new(
        Rbac { revoked: false },
        exec.clone(),
        &Auth::new(actor, "t"),
        GateDecision::Flow,
        1000,
    )
    .with_route(route("Run", OPERATOR, None))
    .with_route(route(
        "Guarded",
        OPERATOR,
        Some(StateGuard {
            field: "status",
            value: "ready",
        }),
    ))
}

fn frame(id: &str, capability: &str, node: Option<&str>) -> String {
    let mut v = serde_json::json!({
        "type": "submitAction",
        "id": id,
        "capability": capability,
        "handler": "h",
        "parameters": { "command": "x" }
    });
    if let Some(n) = node {
        v["node"] = serde_json::Value::String(n.to_owned());
    }
    v.to_string()
}

fn types(frames: &[String]) -> Vec<String> {
    frames
        .iter()
        .map(|f| {
            serde_json::from_str::<serde_json::Value>(f).unwrap()["type"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

fn result_text(frames: &[String]) -> String {
    frames
        .iter()
        .map(|f| serde_json::from_str::<serde_json::Value>(f).unwrap())
        .find(|v| v["type"] == "sendActionResult")
        .map(|v| v["result"].as_str().unwrap_or("").to_owned())
        .unwrap_or_default()
}

#[test]
fn f24_same_wire_id_delivered_twice_runs_twice() {
    let exec = Counting::default();
    let d = daemon(&exec, "op");
    let f = frame("aaaaaaaaaaaa-1", "Run", None);
    let a = d.react(&f);
    let b = d.react(&f);
    println!(
        "F24 replies {:?} / {:?}, executor count {}",
        types(&a),
        types(&b),
        exec.count()
    );
    assert_eq!(exec.count(), 2, "F24 fires: no dedup on the wire id");
}

#[test]
fn f24_control_distinct_ids_run_once_each() {
    let exec = Counting::default();
    let d = daemon(&exec, "op");
    let _ = d.react(&frame("aaaaaaaaaaaa-1", "Run", None));
    assert_eq!(exec.count(), 1);
    let _ = d.react(&frame("aaaaaaaaaaaa-2", "Run", None));
    assert_eq!(exec.count(), 2);
}

#[test]
fn f25_refused_frame_is_acknowledged_in_the_same_batch() {
    let exec = Counting::default();
    let d = daemon(&exec, "intruder");
    let out = d.react(&frame("aaaaaaaaaaaa-3", "Run", None));
    let t = types(&out);
    let r = result_text(&out);
    println!("F25 reply batch {t:?}, result {r}");
    assert_eq!(t, vec!["acknowledged", "sendActionResult"]);
    assert!(r.contains("denied"), "gate refused with Failed (Denied)");
    assert_eq!(exec.count(), 0);
}

#[test]
fn f25_control_allowed_frame_acks_and_executes() {
    let exec = Counting::default();
    let d = daemon(&exec, "op");
    let out = d.react(&frame("aaaaaaaaaaaa-4", "Run", None));
    assert_eq!(types(&out), vec!["acknowledged", "sendActionResult"]);
    assert!(result_text(&out).contains("ran"));
    assert_eq!(exec.count(), 1);
}

#[test]
fn f26_guarded_action_refused_whatever_node_is_supplied() {
    let exec = Counting::default();
    let d = daemon(&exec, "op");
    let with = d.react(&frame(
        "aaaaaaaaaaaa-5",
        "Guarded",
        Some("0c040000-0001-0002-0003-000000000004"),
    ));
    let without = d.react(&frame("aaaaaaaaaaaa-6", "Guarded", None));
    println!(
        "F26 guarded with node: {}, without: {}",
        result_text(&with),
        result_text(&without)
    );
    assert!(result_text(&with).contains("escalated"));
    assert!(result_text(&without).contains("escalated"));
    assert_eq!(
        exec.count(),
        0,
        "F26 fires: guarded action never runs via the daemon"
    );
}

#[test]
fn f26_control_unguarded_action_executes() {
    let exec = Counting::default();
    let d = daemon(&exec, "op");
    let out = d.react(&frame(
        "aaaaaaaaaaaa-7",
        "Run",
        Some("0c040000-0001-0002-0003-000000000004"),
    ));
    assert!(result_text(&out).contains("ran"));
    assert_eq!(exec.count(), 1);
}

// ── F30: crash after effect, before the completion record ──
//
// Nothing persists an invocation past `Committed` (ledger A17), so a crash
// between the effect and any completion record loses the invocation. The
// redelivered request builds a fresh `Pending` invocation, as the daemon does
// per frame (A12). The kill is modelled in-process: the invocation is dropped.

fn deliver(exec: &Counting, crash_before_effect: bool) {
    let rbac = Rbac { revoked: false };
    let d = def("P", OPERATOR, None);
    let mut inv = pending("P");
    if !crash_before_effect {
        let _ = dispatch(exec, "P", &rbac, "op", &d, &mut inv);
    }
    drop(inv); // the process dies here: no completion record exists anywhere
}

#[test]
fn f30_effect_then_crash_then_redelivery_applies_twice() {
    let exec = Counting::default();
    deliver(&exec, false); // effect ran, then crash
    deliver(&exec, false); // redelivery after restart
    println!(
        "F30 side effects after crash-after-effect + redelivery: {}",
        exec.count()
    );
    assert_eq!(exec.count(), 2, "F30 fires: the effect was applied twice");
}

#[test]
fn f30_control_crash_before_effect_applies_once() {
    let exec = Counting::default();
    deliver(&exec, true); // crash before the effect
    deliver(&exec, false); // redelivery
    assert_eq!(exec.count(), 1);
}
