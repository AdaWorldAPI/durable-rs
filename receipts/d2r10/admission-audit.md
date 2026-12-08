# Admission re-derivation audit
lance-graph 075602c, OGAR e1e3734 (read-only). F27 path also read in durable-rs and rs-graph-llm.
Grades: **IN SOURCE** (file:line, read) or **INFERRED**.

## Files read
- lance-graph: contract/src/action.rs (150-400), contract/src/hotplug.rs (20-60, 700-735), contract/src/rbac.rs (grep: 336-380 trait sigs), r2il/src/binding.rs (1-260, 440-700), dt64/src/lib.rs (28-67, 340-430, 1190-1270), dt64/src/dr.rs (350-590), dt64/src/lane.rs (500-540), mailbox-lanes/src/act.rs (1-300, 540-700), planner/src/temporal.rs (10-220), lance-graph-ogar/src/lib.rs (550-600), dir-sim/src/actors.rs (1-120), dir-sim/src/lib.rs (grep 14-18)
- OGAR: ogar-rbac/src/group_policy.rs (all), ogar-rbac/src/lib.rs (1-200), ogar-rbac/src/role_template.rs (1-60), ogar-auth/src/user.rs (265-324), ogar-vocab/src/lib.rs (455-660, 737-745), ogar-action-handler/src/lib.rs (160-245), ogar-action-handler/src/dt64.rs (245-294)
- durable-rs/probes/d2r-gate/tests/gate.rs (1-200); rs-graph-llm/graph-flow-action/src/lib.rs (300-335)

## Short answer
- **No.** A historical admission cannot be re-derived deterministically from immutable inputs today. Three inputs are immutable or versioned: method behaviour (DT64 D5 plus the binding digest), group→role policy (`GroupRolePolicy::as_of`) and routing (`routed_at`). Four decision inputs are none of these: role→class grants, the permit, the guard value and the MUL verdict. They are mutable, caller-supplied, or never recorded. The principal is not recorded on the contract invocation at all.
- **Current authorization:** two disjoint gates, and neither reads a version. (1) `commit_via` reads the live `ClassRbac` table (OGAR actions). (2) `run_checked` reads a caller-held `ExecPermit` list (DT64/R2IL methods). The issuer of an `ExecPermit` is explicitly undecided.
- **Revocation:** honoured on a fresh invocation. NOT honoured on a re-drive of a Committed `ActionInvocation`, because sticky-terminal returns before RBAC (F27 FIRES). On the DT64 path a re-drive via `apply` re-runs the permit check against the caller's *current* permit. That honours whatever the caller passes, so there is no revocation source behind it.

## 1. Principal identity
- contract `ActionInvocation` has **no actor field**: action.rs:185-209 fields are `object_class, predicate, object_instance, state, cycle, idempotency_key, trace_id, emitted_at_millis`. The actor is a call argument only: action.rs:328-332 `commit_via<R: ClassRbac>(&mut self, def, rbac: &R, actor_id: ActorId<'_>, …)`. `ActorId<'a> = &'a str` (rbac.rs:336). IN SOURCE.
- OGAR `ogar_vocab::ActionInvocation` (ogar-vocab lib.rs:592-625) records `subject: ActionSubject`, which is a *kind* (`User/System/Cron/Trigger/Cascade`, :631-643), and `lokal.actor: Option<String>` (:737-740 "Actor identity that should handle this invocation"). That is the handler actor, not a verified principal. IN SOURCE.
- Canonical principal: `ogar_auth::User.subject` (user.rs:278 "The stable subject string handed to authorization"). `AuthenticatedUser` is "**Descriptive, not a proof.** Its fields are public, so any code can build one" (user.rs:298-300). `OgarRbac::authorize_user` passes `identity.user.subject.as_str()` (ogar-rbac lib.rs:164). IN SOURCE.
- lance-graph DT64/R2IL path: **no principal at all.** `ActContext{route, rev, scope, focus, lens, permit}` (act.rs:112-120). `ExecPermit{methods: Vec<MethodRef>}` (binding.rs:140-146: "a lab permission, not a production authorization: who issues it is not decided"). durable-rs 08 doc says the same ("`run` takes a permit, not an actor"). IN SOURCE.
- `CapabilityAuthority::activate(&HotPlug)` (hotplug.rs:720-726) and `OgarAuthority` (lance-graph-ogar lib.rs:565-567) authorize a *consumer's classid activation*: a consumer name plus classids. No principal is involved. IN SOURCE.

## 2. Grant revision / revocation
- **Versioned, group→role only:** `GroupRolePolicy` group_policy.rs:10-13 "The policy is an append-only log. Each change is a [`PolicyVersion`] … every change keeps the [`GrantProvenance`] … [`GroupRolePolicy::as_of`] reads the state at any version." `PolicyChange::Revoke` :53-58; `as_of` replay :156-169; provenance `{by, evidence, at_ms}` :33-40. Revoked ≠ never-named (`Some([])` vs `None`, :15-20). IN SOURCE.
- Role templates: same shape (role_template.rs:4-9, `TemplateVersion` :47-50). IN SOURCE.
- Consumer bridge: dir-sim `GroupRoles::from_policy(state)` "reads one version of it" (actors.rs:20-22, 58-68). The directory itself is `store` "append-only versions" (dir-sim lib.rs:14-18, module doc only, not verified deeper). IN SOURCE (doc-level for dir-sim store).
- **Unversioned, role→class grants and actor→role on the gate path:** `GrantSource::roles_of(actor)` / `grants_of(role) -> &[ClassGrant]` take no version (ogar-rbac lib.rs:83-89). `OgarRbac`'s `ClassRbac` impl delegates live (:168-175). The contract trait `actor_roles(actor)` / `grant_permits(role, class, op)` also takes no version (rbac.rs:371-380). `User.roles: Vec<String>` is "a durable property" with no revision (user.rs:281-283). IN SOURCE.
- **No `GrantSource` implementation over `GroupRolePolicy::as_of` was found.** Implementations read: ogar-rbac lib.rs test fixtures 369/556/604/670/685, ogar-secrets tests/gates.rs:41, lance-graph-ogar rbac_impl.rs:89 (fixture). The search space was both repos' `crates/`, pattern `impl.*GrantSource for`. INFERRED absence over that closed space.
- Scope: `Scope{id: u64}` "Policy, checked as its own guard" (dr.rs:522-527), compared by equality only (dr.rs:548-557). lane.rs:516-519: "**Scope equality is a consistency check … It is not a grant: no authority in this crate issues a `Scope`, so a revoked permission is not observed here.**" IN SOURCE.

## 3. Policy / method revision
- DT64 D5: "A classid's behaviour never changes once registered … Only routing is versioned: [`BindStore::routed_at`] answers which classid a position routed to at a [`RouteVersion`], and that classid's behaviour is the same today as then." (dt64 lib.rs:32-40). IN SOURCE.
- `MethodRef{class, method, sig_rev, guard, stamp}` (lib.rs:371-377). `Stamp{issuer: Weak<()>, binding: u128}` (:389-392). `binding()` is "the binding digest the issuing store held" (:395-400). The digest is FNV-1a 128 under `dt64.binding.v1`, and per :418-428 it "detects a different binding; it does not authenticate one". IN SOURCE.
- **The issuer is a process-local pointer identity** (`Weak::as_ptr` compare, :1201-1206). So a `MethodRef` does not survive a restart as an admissible reference. Only `(class, method, sig_rev, guard witness, binding digest)` is durable data. IN SOURCE (pointer); the restart consequence is INFERRED.
- `admit` checks sig_rev, the guard witness, the stored digest and then the issuer (lib.rs:1239-1269). `admit_routed` requires the class at both the captured route version and now (:1214-1225). IN SOURCE.
- `Prepared.plan_id` is "FNV-1a over the method reference (including its binding digest), the lens and every step" (binding.rs:189-192). `Receipt{plan_id, method, frame: FrameRevisions, …}` (:246-255). This is the closest existing durable record of an admitted run. It names no principal, no permit and no scope. IN SOURCE.
- Contract `ActionDef` (`required_role`, `guard`, `predicate`, `object_class`) carries no revision or digest. OGAR `ActionDef` (ogar-vocab :459-535) has `identity: String` and `kausal`, also with no revision. Contract defs are `&'static`/const in use (gate.rs:66-75, lance-graph-ogar actions.rs:216-219), so they are immutable per build but not addressable by digest. INFERRED.
- ClassView: `fields_at(class, schema_rev)` / `lens_fields_at` exist (contract class_view.rs:1105, 1115). dt64 lib.rs:58-64 says the current basis is "the caller's claim … (it cannot be proved: a view does not say which revision it is now)". IN SOURCE.

## 4. Source revision / temporal context
- `QueryReference{server_id: u16, ref_version: LanceVersion, hlc_tick: Option<u64>, mode, rung}` (temporal.rs:134-157). `hlc_tick` is "`None` single-server. Wakes up under the peer-Raft / cluster-bus policy (deferred)" (:150-152). `Default` is `ref_version = u64::MAX`: "**NOT a knowledge horizon** … Strict-in-name-only" (:162-172). Only `QueryReference::at(v, rung)` pins a version (:188-196). `classify` compares row version with the reference (:206-220). IN SOURCE.
- **Not an input to any admission function.** The signatures of `commit`/`commit_via` (action.rs:266-273, 328-336), `run`/`run_checked` (binding.rs:622-651) and `act`/`apply` (act.rs:230-236, 575-581) were all read; none takes a `QueryReference`. IN SOURCE.
- DT64 frame: `FrameRevisions{source, relation_map, coordinates}` (dr.rs:360-364). `FrameStore::check` admits only "this store's current seal" (:464-484). `issued(frame)` returns the version "the key for reading history" (:440-449). The identity is an `Arc` pointer (:383, 445). IN SOURCE.
- Mailbox (the write target): "the mailbox has no revision that every write moves" (act.rs:33-34); "No revision counter, log or copy of the read columns is kept" (:47). Its only epoch is the owner's `current_cycle` (act.rs:588-593). IN SOURCE.
- Time: `commit`/`commit_via` take `now_millis: u64` from the caller and stamp `emitted_at_millis` only on Flow (action.rs:302-305, 374-377). No wall-clock read happens inside. No HLC is wired into admission. IN SOURCE.

## 5. Where admission is computed, and what it reads
| function | file:line | reads | nature |
|---|---|---|---|
| `ActionInvocation::commit` | contract action.rs:266-310 | `def`, `actor.roles` (ActorContext value), `impact`, `guard_field_value`, `now_millis` | all caller-supplied, none recorded except state + emit ms |
| `ActionInvocation::commit_via` | action.rs:328-382 | `def`, **live** `rbac.actor_roles(actor_id)` + `rbac.grant_permits(...)` (349-358), `impact`, `guard_field_value`, `now_millis` | RBAC table current at call; actor, impact and guard value are not persisted on the invocation |
| `BindStore::admit` / `admit_routed` | dt64 lib.rs:1239-1269 / 1214-1225 | stored binding (immutable, D5), route at captured version **and now** | versioned plus current |
| `prepare` | r2il binding.rs:376+ (doc 54-57) | frame/focus/scope guards, route, basis, `admit` | current frame only |
| `run_checked` | binding.rs:641-666 | issuer (652-654), guards vs `now` (655-657), route (658), **`permit.methods.contains(&plan.method)`** (659-661) | permit is caller-held, mutable, unversioned |
| `act_in` | act.rs:277-299 | `admit_routed`, `resolve_at(view, route.version, …)`, `check_scope(lanes, ctx.scope)` | scope is caller-asserted |
| `apply` (re-drive of an Intent) | act.rs:575-603 | owner id, `current_cycle`, then **re-runs `act` with the caller's current `ctx`** (594-597) | re-checks today's permit/scope |

## 6. "Admitted then" vs "permitted now"
- **F27 confirmed in code.** `commit_via` returns early on a terminal state, before RBAC: action.rs:337-340 "Sticky terminal — already adjudicated, not re-adjudicated." `dispatch_via` then runs the handler on `Committed`: rs-graph-llm graph-flow-action/src/lib.rs:329-330 `match inv.commit_via(...) { ActionState::Committed => handler.handle(action, inv), …`. Falsifier: durable-rs gate.rs:175-185 (`Rbac{revoked:true}` re-drive gives `exec.count()==2`, "F27 fires"). Control: gate.rs:187-195 (fresh invocation, revoked actor, `Denied`, 0 calls). IN SOURCE. F21/F22 come from the same sticky arm (gate.rs:96-137).
- OGAR executors assume upstream authorization: ogar-action-handler lib.rs:170-174 "this reference executor assumes its caller already authorized the action". IN SOURCE.
- The DT64 path separates the two by construction: `admit` is "not authorization" (binding.rs:59-61, 141-142), and `run_checked` re-checks the permit on every run, including `apply`'s re-run. "Permitted now" is therefore only as current as the `ExecPermit` the caller holds. No authority issues or revokes one (binding.rs:140-142). IN SOURCE.
- No code records "was admitted under grant version R". `Receipt` and `Intent` (act.rs:158-167) carry no permit, scope, principal or policy version. IN SOURCE.

## (a) Authority map
| input | owner | file:line | status |
|---|---|---|---|
| principal subject | ogar-auth `User.subject` | user.rs:278 | mutable struct (pub fields), not on contract invocation |
| invocation's actor | caller arg to `commit_via` | action.rs:332 | not persisted |
| group→role | ogar-rbac `GroupRolePolicy` | group_policy.rs:87-169 | **versioned** (PolicyVersion, as_of, provenance) |
| directory membership | dir-sim `VersionStore` | dir-sim lib.rs:14-18,71 | versioned (doc-level) |
| actor→role on gate | `GrantSource::roles_of` / `User.roles` | ogar-rbac lib.rs:86; user.rs:283 | **mutable**, no version |
| role→class grant | `GrantSource::grants_of` → `grants_permit` | ogar-rbac lib.rs:89,174 | **mutable**, no version |
| action policy (required_role, guard) | contract `ActionDef` | action.rs:279-299 | static per build; no digest/revision (INFERRED) |
| DT64 method behaviour | `BindStore` binding + digest | dt64 lib.rs:32-40, 371-400 | **immutable (D5) + digest** |
| route position→class | `BindStore::routed_at` | dt64 lib.rs:1103 | **versioned** (RouteVersion) |
| class basis | `ClassView::fields_at(schema_rev)` | class_view.rs:1105 | versioned where the source keeps history; else the caller's claim |
| exec permit | `ExecPermit` | binding.rs:144 | **mutable**, issuer undecided |
| scope | `Scope{id}` | dr.rs:525 | caller-asserted, not a grant |
| frame | `FrameStore`/`FrameRevisions` | dr.rs:360-449 | versioned numbers, but process-pointer identity |
| guard field value | caller arg | action.rs:333 | not recorded |
| mailbox row state | `MailboxSoA` | act.rs:33-34,47 | **no revision** (cycle only) |
| MUL impact | caller `GateDecision` | action.rs:301-308 | not recorded |
| time | caller `now_millis`; `QueryReference` | action.rs:335; temporal.rs:134-196 | caller value; HLC deferred; not wired |

## (b) Minimal immutable tuple to reproduce one decision
| # | element | status |
|---|---|---|
| 1 | principal id (canonical subject) bound to the invocation | ABSENT on contract `ActionInvocation`; EXISTS-MUTABLE in `User` |
| 2 | directory membership version (actor→groups) | EXISTS-VERSIONED (dir-sim; doc-level) |
| 3 | group→role `PolicyVersion` | EXISTS-VERSIONED |
| 4 | role→class grant revision | **ABSENT** (`grants_of` unversioned) |
| 5 | action/method identity + digest (`class, method, sig_rev, guard witness, binding u128`) | EXISTS-VERSIONED for DT64; ABSENT (no digest) for contract `ActionDef` |
| 6 | `RouteVersion` at admission | EXISTS-VERSIONED |
| 7 | `SchemaRev` of the class basis | EXISTS-VERSIONED (proved only when the view keeps `fields_at`) |
| 8 | source revision of the guard input (`FrameRevisions` / Lance version / `QueryReference::at`) | EXISTS (types) but not captured by admission; mailbox has no revision: ABSENT for that target |
| 9 | permit/grant set version for exec | **ABSENT** (`ExecPermit` unversioned, no issuer) |
| 10 | MUL impact inputs/verdict | **ABSENT** (not recorded) |
| 11 | decision instant (HLC/version) | ABSENT for admission (`hlc_tick` deferred) |
| 12 | decision-function version | ABSENT (INFERRED: no algorithm tag anywhere read) |

## (c) Gaps
1. The role→class grant table has no revision, so "grants as of R" cannot be read for the `commit_via` gate. Only group→role is versioned. The versioned policy is also not wired into any `GrantSource`.
2. The principal is not on the contract `ActionInvocation`, and the guard value, MUL verdict and source version are never recorded. Even with versioned grants the decision could not be replayed.
3. Sticky terminal makes a re-drive skip RBAC, so revocation is not honoured (F27). "Admitted then" is silently reused as "permitted now".
4. `ExecPermit` has no issuer, version or revocation path (binding.rs:140-142). `Scope` is explicitly not a grant (lane.rs:516-519).
5. `Stamp.issuer`, `FrameStore` and `Frame` identities are `Arc`/`Weak` pointers, so a replay in another process cannot re-admit. Only the digests and revision numbers are durable.
6. `QueryReference` (with HLC) exists but feeds no admission. Its default is unbounded (temporal.rs:162-172).
7. The mailbox write target keeps no revision (act.rs:33-34). `apply` re-derives by *re-running* under an exclusive borrow, not by reading history.
8. Two RBAC inputs coexist: `ActorContext.roles` (via `commit`) and `ClassRbac` (via `commit_via`). Neither is versioned. INFERRED: a replay would also need to know which gate ran.
