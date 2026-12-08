//! D2-R11 §8: relational presentation and relational landing as two
//! directions of one address correspondence, checked as a commuting diagram:
//!
//! ```text
//! G(L_R(S)) ≡ R(G(S))
//! ```
//!
//! - `S`: two relations, `roles_users (user, role)` and
//!   `permissions_roles (role, permission)`, held as a cube's lanes over one
//!   DR tile. Fixture as lance-graph-xlog's `cube_pg_bijection` example,
//!   duplicates included.
//! - `G`, the glove: `CubeLanes` lent through `LaneBinding::borrow_all_present`
//!   (#2160). Each relation is two `&[u32]` coordinate lanes, read in place.
//! - `L_R`, the native landing of `R = roles_users ⋈_role permissions_roles`:
//!   the join is computed as an address correspondence only: one counting
//!   pass over the right relation's role lane, then a pair of row-position
//!   lanes `(index_l[k], index_r[k])`. The destination lanes are filled by
//!   address, `u[k] = user_l[index_l[k]]` and so on. They hold coordinates;
//!   no id is decoded and no map lookup is made. They land through
//!   `MapLog::advance_lanes` and the cycle writer into Lance, together with
//!   the tile map, as one cycle.
//! - `G` again, after landing: a fresh process restores the log from Lance
//!   and reads the landed lanes and the landed map.
//! - The oracle, `R(G(S))` in tuple form: a nested-loop join over the raw key
//!   pairs, computed in the supervisor, never from Lance. The cube's own
//!   `materialize_rows` is a second oracle.
//!
//! The witness materializes tuples to compare them. The landing does not.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use lance_graph::graph::cycle_sink::LanceCycleWriter;
use lance_graph_contract::class_view::{ClassId, ClassView, WideFieldMask};
use lance_graph_contract::ontology::{DisplayTemplate, FieldRef};
use lance_graph_dt64::dr::{LocalMap, MapTable, Scope, TileId, VersionClock, Width};
use lance_graph_dt64::{BindStore, ClassSchema, Extent, LaneRequest, RouteAt, SchemaRev};
use lance_graph_dt64_lance::{restore, LaneValues, MapLog, OwnedLaneValues, Settled};
use lance_graph_intake::{ShapeConfig, Table};
use lance_graph_mask_risc::LaneRef;
use lance_graph_supervisor::cycle_writer::cycle_writer;
use lance_graph_xlog::cube::{Cube, CubeLanes};

const OWNER: u32 = 42;
const TILE: TileId = 7;
const READER: Scope = Scope { id: 4 };
const USER: u32 = 1;
const ROLE: u32 = 2;
const PERMISSION: u32 = 3;
/// Destination fields: 0 `code`, 1 `user`, 2 `role`, 3 `permission`.
const F_U: u8 = 1;
const F_R: u8 = 2;
const F_P: u8 = 3;
/// Rows per landed lane tile.
const TILE_ROWS: usize = 256;

struct Rel {
    name: &'static str,
    columns: [&'static str; 2],
    classes: [u32; 2],
    class: u32,
    position: u16,
}

const ROLES_USERS: Rel = Rel {
    name: "roles_users",
    columns: ["user_id", "role_id"],
    classes: [USER, ROLE],
    class: 0x7F20_0001,
    position: 2,
};
const PERMISSIONS_ROLES: Rel = Rel {
    name: "permissions_roles",
    columns: ["role_id", "permission_id"],
    classes: [ROLE, PERMISSION],
    class: 0x7F21_0001,
    position: 3,
};

fn global(class: u32, key: u32) -> u32 {
    class << 24 | key
}

fn predicate(rel: &Rel, col: usize) -> String {
    format!("zammad:{}/{}", rel.name, rel.columns[col])
}

/// The two relations' keys, with duplicates: `(1, 3)` twice in roles_users,
/// `(2, 3)` and `(2, 6)` twice in permissions_roles.
fn seeded() -> [Vec<(u32, u32)>; 2] {
    let mut ru: Vec<(u32, u32)> = (1..=6u32)
        .flat_map(|u| {
            (1..=12u32)
                .filter(move |r| (u + r) % 2 == 0)
                .map(move |r| (u, r))
        })
        .collect();
    ru.push((1, 3));
    let mut pr: Vec<(u32, u32)> = (1..=12u32)
        .flat_map(|r| {
            (1..=20u32)
                .filter(move |p| r * p % 3 == 0)
                .map(move |p| (r, p))
        })
        .collect();
    pr.extend([(2, 3), (2, 6)]);
    [ru, pr]
}

fn globals() -> [Vec<(u32, u32)>; 2] {
    let k = seeded();
    let g = |rel: &Rel, keys: &[(u32, u32)]| -> Vec<(u32, u32)> {
        keys.iter()
            .map(|&(a, b)| (global(rel.classes[0], a), global(rel.classes[1], b)))
            .collect()
    };
    [g(&ROLES_USERS, &k[0]), g(&PERMISSIONS_ROLES, &k[1])]
}

/// DR's map: every id of the three classes, in ascending order, one tile.
fn the_map() -> LocalMap {
    let ids: BTreeSet<u64> = globals()
        .iter()
        .flatten()
        .flat_map(|&(a, b)| [u64::from(a), u64::from(b)])
        .collect();
    let ids: Vec<u64> = ids.into_iter().collect();
    LocalMap::prepare(Width::W256, &ids).expect("map")
}

struct View(Vec<(ClassId, Vec<FieldRef>)>);

impl ClassView for View {
    fn fields(&self, class: ClassId) -> &[FieldRef] {
        self.0
            .iter()
            .find(|(c, _)| *c == class)
            .map_or(&[], |(_, f)| f.as_slice())
    }
    fn template(&self, _class: ClassId) -> DisplayTemplate {
        DisplayTemplate::Card
    }
    fn dolce_category_id(&self, _class: ClassId) -> u8 {
        0
    }
}

/// `S` and the means to glove it: the map table, the cube over it, the class
/// view, the bind store and each relation's route.
struct Substrate {
    table: MapTable,
    cube: Cube,
    view: View,
    store: BindStore,
    routes: Vec<RouteAt>,
}

fn substrate() -> Substrate {
    let rels = [&ROLES_USERS, &PERMISSIONS_ROLES];
    let mut table = MapTable::new(1, 1);
    table.advance(1, 1, vec![(TILE, Some(the_map()))]);
    let g = globals();
    let cube = Cube::new(&table, &table.seal(), TILE, &[&g[0], &g[1]]).expect("cube");
    let view = View(
        rels.iter()
            .map(|r| {
                (
                    (r.class >> 16) as ClassId,
                    (0..2)
                        .map(|c| FieldRef::new(predicate(r, c), r.columns[c]))
                        .collect(),
                )
            })
            .collect(),
    );
    let mut store = BindStore::new();
    for r in rels {
        store
            .register(
                &view,
                r.class,
                ClassSchema {
                    schema_rev: SchemaRev(1),
                    field_count: 2,
                    extent: Extent::DR64_CUBE,
                },
                Vec::new(),
            )
            .expect("register");
    }
    let routes = rels
        .iter()
        .map(|r| RouteAt {
            position: r.position,
            version: store.route(r.position, r.class).expect("route"),
        })
        .collect();
    Substrate {
        table,
        cube,
        view,
        store,
        routes,
    }
}

/// The glove: relation `no`'s two coordinate lanes, lent through one
/// `borrow_all_present`, handed to `f` in place.
fn glove<R>(s: &Substrate, no: u32, f: impl FnOnce(&[u32], &[u32]) -> R) -> R {
    let rel = [&ROLES_USERS, &PERMISSIONS_ROLES][no as usize];
    let (p0, p1) = (predicate(rel, 0), predicate(rel, 1));
    let source = CubeLanes::new(
        &s.cube,
        &s.table,
        no,
        rel.class,
        [p0.as_str(), p1.as_str()],
        READER,
    );
    let frame = s.table.seal();
    let binding = s
        .store
        .bind_lanes(
            &s.view,
            s.table.frames(),
            &source,
            LaneRequest {
                route: s.routes[no as usize],
                rev: SchemaRev(1),
                fields: &WideFieldMask::from_positions(&[0, 1]),
                frame: &frame,
                scope: READER,
                selection: source.space(),
            },
        )
        .expect("bind");
    let mut cols: [&[u32]; 2] = [&[], &[]];
    for item in binding
        .borrow_all_present(&s.store, &s.view, s.table.frames(), &source)
        .expect("check")
    {
        let (field, lane, live) = item.expect("lane");
        let LaneRef::U32(values) = lane else {
            panic!("a relation lane is u32")
        };
        assert!((0..values.len()).all(|i| live[i / 64] >> (i % 64) & 1 == 1));
        cols[usize::from(field)] = values;
    }
    f(cols[0], cols[1])
}

/// `R` as an address correspondence: the row positions `(index_l, index_r)`
/// of every joined pair, left row order then right row order. One counting
/// pass over the right join lane; no value is read but a join coordinate.
fn correspond(jl: &[u32], jr: &[u32], coords: usize) -> (Vec<u32>, Vec<u32>) {
    let mut start = vec![0u32; coords + 1];
    for &j in jr {
        start[j as usize + 1] += 1;
    }
    for j in 0..coords {
        start[j + 1] += start[j];
    }
    let mut fill = start.clone();
    let mut at = vec![0u32; jr.len()];
    for (i, &j) in jr.iter().enumerate() {
        at[fill[j as usize] as usize] = i as u32;
        fill[j as usize] += 1;
    }
    let (mut il, mut ir) = (Vec::new(), Vec::new());
    for (i, &j) in jl.iter().enumerate() {
        for &r in &at[start[j as usize] as usize..start[j as usize + 1] as usize] {
            il.push(i as u32);
            ir.push(r);
        }
    }
    (il, ir)
}

/// The destination binding: an intake table whose fields 1..=3 are the
/// landed `user`, `role` and `permission` lanes.
fn destination() -> Table {
    let rows: Vec<Vec<Option<&str>>> = vec![vec![Some("J01"), Some("1"), Some("2"), Some("3")]];
    Table::from_rows(
        "join",
        0x0302_0000,
        &["code", "user", "role", "permission"],
        &rows,
        &ShapeConfig::default(),
    )
    .unwrap()
}

fn emit(tag: &str, body: &str) {
    println!("@@{tag}={body}@@");
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// `u.r.p` per row, `;`-separated.
fn line(rows: &[(u32, u32, u32)]) -> String {
    rows.iter()
        .map(|(u, r, p)| format!("{u}.{r}.{p}"))
        .collect::<Vec<_>>()
        .join(";")
}

fn parse(s: &str) -> Vec<(u32, u32, u32)> {
    s.split(';')
        .filter(|t| !t.is_empty())
        .map(|t| {
            let v: Vec<u32> = t.split('.').map(|x| x.parse().unwrap()).collect();
            (v[0], v[1], v[2])
        })
        .collect()
}

// ── child entry points ──

/// `L_R(S)`: joins through the glove, fills the destination lanes by
/// address and lands them, with the tile map, as one cycle. `D2R_DISABLE`:
/// `dedup` drops repeated correspondences (bag → set); `order` lands right
/// row order first.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the r* tests"]
async fn phase_land() {
    let s = substrate();
    let lookups = s.table.map(&s.table.seal(), TILE).unwrap().lookups();
    let coords = s.table.map(&s.table.seal(), TILE).unwrap().len();
    // Glove both relations; the correspondence holds positions only.
    let (mut il, mut ir) = glove(&s, 0, |_, role_l| {
        glove(&s, 1, |role_r, _| correspond(role_l, role_r, coords))
    });
    match env("D2R_DISABLE").as_deref() {
        Some("dedup") => {
            let mut seen = BTreeSet::new();
            let keep: Vec<bool> = glove(&s, 0, |user_l, role_l| {
                glove(&s, 1, |_, perm_r| {
                    il.iter()
                        .zip(&ir)
                        .map(|(&a, &b)| {
                            seen.insert((
                                user_l[a as usize],
                                role_l[a as usize],
                                perm_r[b as usize],
                            ))
                        })
                        .collect()
                })
            });
            let mut k = keep.iter();
            il.retain(|_| *k.next().unwrap());
            let mut k = keep.iter();
            ir.retain(|_| *k.next().unwrap());
        }
        Some("order") => {
            let mut idx: Vec<usize> = (0..il.len()).collect();
            idx.sort_by_key(|&k| (ir[k], il[k]));
            (il, ir) = (
                idx.iter().map(|&k| il[k]).collect(),
                idx.iter().map(|&k| ir[k]).collect(),
            );
        }
        _ => {}
    }
    // Destination lanes, filled by address: `dst[k] = src[index[k]]`.
    let rows = il.len();
    let tiles = rows.div_ceil(TILE_ROWS);
    let mut u = vec![0u32; tiles * TILE_ROWS];
    let mut r = vec![0u32; tiles * TILE_ROWS];
    let mut p = vec![0u32; tiles * TILE_ROWS];
    // `D2R_DISABLE=decode`: route every value through its global id and back
    // (id -> map lookup -> coordinate), the associative path. Same values.
    let decode = env("D2R_DISABLE").as_deref() == Some("decode");
    let frame = s.table.seal();
    let map = s.table.map(&frame, TILE).unwrap();
    let via = |c: u32| -> u32 {
        if decode {
            let g = map.global(c as u8).unwrap();
            u32::from(map.local(g).unwrap())
        } else {
            c
        }
    };
    glove(&s, 0, |user_l, role_l| {
        glove(&s, 1, |_, perm_r| {
            for k in 0..rows {
                u[k] = via(user_l[il[k] as usize]);
                r[k] = via(role_l[il[k] as usize]);
                p[k] = via(perm_r[ir[k] as usize]);
            }
        })
    });
    let after = s.table.map(&s.table.seal(), TILE).unwrap().lookups();
    let mut presence = vec![[0u64; TILE_ROWS / 64]; tiles];
    for k in 0..rows {
        presence[k / TILE_ROWS][(k % TILE_ROWS) / 64] |= 1 << (k % 64);
    }
    let dest = destination();
    let binding = dest.witness().binding.clone();
    let mut lane_tiles = Vec::new();
    for t in 0..tiles {
        let span = t * TILE_ROWS..(t + 1) * TILE_ROWS;
        for (f, lane) in [(F_U, &u), (F_R, &r), (F_P, &p)] {
            lane_tiles.push((
                f,
                t as TileId,
                LaneValues::U32(&lane[span.clone()]),
                &presence[t][..],
            ));
        }
    }
    let sink = LanceCycleWriter::open(env("D2R_DATASET").unwrap())
        .await
        .unwrap();
    let head = sink.head();
    let (writer, handle) = cycle_writer(sink, head, 8);
    let (_exit, v) = tokio::join!(writer.run(), async {
        let mut log = MapLog::create(handle, OWNER, 1, 1, VersionClock::new()).unwrap();
        let v = log
            .advance_lanes(1, 1, vec![(TILE, Some(the_map()))], &binding, &lane_tiles)
            .unwrap();
        match log.settle_next().await {
            Some(Settled::Applied(x)) if x == v => {}
            other => panic!("did not seal: {other:?}"),
        }
        v
    });
    emit(
        "LAND",
        &format!(
            "rows={rows};tiles={tiles};version={};lookups={}",
            v.0,
            after - lookups
        ),
    );
}

/// `G` after landing: restores in a fresh process, reads the landed lanes
/// in tile and row order, and decodes each coordinate through the landed
/// map, at the edge.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process entry point; run by the r* tests"]
async fn phase_read() {
    let sink = LanceCycleWriter::open(env("D2R_DATASET").unwrap())
        .await
        .unwrap();
    let r = restore(&sink, OWNER, VersionClock::new()).await.unwrap();
    let frame = r.table.seal();
    let map = r.table.map(&frame, TILE).unwrap();
    let dest = destination();
    let binding = dest.witness().binding.clone();
    let lane = |f: u8| binding.addr(f).unwrap().lane;
    let key = |c: u32| (map.global(c as u8).unwrap() & 0xFF_FFFF) as u32;
    let mut out = Vec::new();
    for t in 0.. {
        let get = |f: u8| match r.lanes.get(&(lane(f), t as TileId)) {
            Some((OwnedLaneValues::U32(v), p)) => Some((v.clone(), p.clone())),
            Some(other) => panic!("lane kind {other:?}"),
            None => None,
        };
        let (Some((u, pu)), Some((ro, _)), Some((pe, _))) = (get(F_U), get(F_R), get(F_P)) else {
            break;
        };
        for k in 0..u.len() {
            if pu[k / 64] >> (k % 64) & 1 == 1 {
                out.push((key(u[k]), key(ro[k]), key(pe[k])));
            }
        }
    }
    emit("READ", &line(&out));
}

// ── supervisor ──

/// `R(G(S))` in tuple form: a nested-loop join over the raw keys, left row
/// order then right row order. Never reads Lance.
fn oracle() -> Vec<(u32, u32, u32)> {
    let [ru, pr] = seeded();
    let mut out = Vec::new();
    for &(u, r) in &ru {
        for &(r2, p) in &pr {
            if r == r2 {
                out.push((u, r, p));
            }
        }
    }
    out
}

/// The cube's own `materialize_rows` over the same join, keys stripped of
/// their class.
fn cube_rows() -> Vec<(u32, u32, u32)> {
    let mut s = substrate();
    let l = s.cube.scan(0).unwrap();
    let r = s.cube.scan(1).unwrap();
    let j = s.cube.join(l, 1, r, 0).unwrap();
    s.cube
        .materialize_rows(&s.table, j)
        .unwrap()
        .into_iter()
        .map(|(a, b, c)| {
            (
                (a & 0xFF_FFFF) as u32,
                (b & 0xFF_FFFF) as u32,
                (c & 0xFF_FFFF) as u32,
            )
        })
        .collect()
}

fn once(phase: &str, dir: &Path, tag: &str, extra: &[(&str, &str)]) -> String {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args([
        "--ignored",
        "--exact",
        phase,
        "--nocapture",
        "--test-threads=1",
    ])
    .env("D2R_DATASET", dir.join("j.lance"));
    for (k, v) in extra {
        c.env(k, v);
    }
    let out = c.output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{phase}:\n{s}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let i = s.find(&format!("@@{tag}=")).unwrap() + tag.len() + 3;
    s[i..i + s[i..].find("@@").unwrap()].to_string()
}

fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn sorted(mut v: Vec<(u32, u32, u32)>) -> Vec<(u32, u32, u32)> {
    v.sort_unstable();
    v
}

/// Lands in one process, reads back in another. Returns the land report and
/// the rows read.
fn land_and_read(name: &str, disable: Option<&str>) -> (String, Vec<(u32, u32, u32)>) {
    let dir = workdir(name);
    let extra: Vec<(&str, &str)> = disable.map(|d| ("D2R_DISABLE", d)).into_iter().collect();
    let land = once("phase_land", &dir, "LAND", &extra);
    let read = parse(&once("phase_read", &dir, "READ", &[]));
    (land, read)
}

/// R1. FAILS IF: the landed join, re-exposed after a restart, differs from
/// the tuple oracle as a bag or in order (left row order, then right row
/// order, the order `materialize_rows` documents); or the oracle and the
/// cube's own `materialize_rows` disagree; or computing and filling the
/// landing made any global→local map lookup.
#[test]
fn r1_landed_join_commutes_with_the_tuple_join() {
    let want = oracle();
    assert_eq!(cube_rows(), want, "materialize_rows vs the tuple oracle");
    let (land, got) = land_and_read("r1", None);
    println!("R1 land: {land}");
    println!(
        "R1 rows: oracle={} landed={} distinct-oracle={}",
        want.len(),
        got.len(),
        want.iter().collect::<BTreeSet<_>>().len()
    );
    assert!(land.ends_with(";lookups=0"), "{land}");
    assert!(
        land.contains(";tiles=2;"),
        "the join spans two lane tiles: {land}"
    );
    assert_eq!(sorted(got.clone()), sorted(want.clone()), "as a bag");
    assert_eq!(got, want, "in order");
}

/// R2. The multiplicity disable: the landing keeps each distinct
/// correspondence once. FAILS IF: the comparison does not see it (the bag
/// differs only by the fixture's duplicate rows).
#[test]
fn r2_dropping_join_multiplicity_is_seen() {
    let want = oracle();
    let (land, got) = land_and_read("r2", Some("dedup"));
    println!(
        "R2 land: {land}; landed={} oracle={}",
        got.len(),
        want.len()
    );
    assert_ne!(sorted(got.clone()), sorted(want.clone()));
    let distinct: BTreeSet<_> = want.iter().collect();
    assert_eq!(got.len(), distinct.len());
}

/// R3. The order disable: the landing goes in right row order. FAILS IF: the
/// ordered comparison does not see it while the bag comparison holds.
#[test]
fn r3_landing_order_is_checked_apart_from_the_bag() {
    let want = oracle();
    let (land, got) = land_and_read("r3", Some("order"));
    println!("R3 land: {land}");
    assert_eq!(sorted(got.clone()), sorted(want.clone()), "same bag");
    assert_ne!(got, want, "different order");
}

/// R4. The address disable: every landed value goes through its global id
/// and a map lookup back to the same coordinate. FAILS IF: the lookup count
/// R1 asserts zero does not move, while the landed rows stay equal.
#[test]
fn r4_an_associative_landing_is_seen_by_the_lookup_count() {
    let (land, got) = land_and_read("r4", Some("decode"));
    println!("R4 land: {land}");
    assert!(!land.ends_with(";lookups=0"), "{land}");
    assert_eq!(got, oracle());
}
