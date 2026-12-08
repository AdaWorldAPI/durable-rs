//! F32 (docs/d2r/04-falsifiers.md): a MethodRef is not an authority across
//! stores or processes; the binding digest is the persistable version claim.
//! Helpers follow lance-graph-dt64/tests/bind_store.rs:14-171.

use lance_graph_contract::class_view::{ClassId, ClassView, WideFieldMask};
use lance_graph_contract::ontology::{DisplayTemplate, FieldRef};
use lance_graph_contract::set_algebra::{Logic, SetExpr};
use lance_graph_contract::set_rules::{Population, Truth};
use lance_graph_dt64::{
    view_class, AlgebraRef, BindStore, ClassSchema, Effect, Extent, Guard, MethodBinding,
    MethodId, Refusal, SchemaRev, SigRev, ValueDemand,
};

struct View {
    class: ClassId,
    fields: Vec<FieldRef>,
}
impl ClassView for View {
    fn fields(&self, class: ClassId) -> &[FieldRef] {
        if class == self.class { &self.fields } else { &[] }
    }
    fn template(&self, _class: ClassId) -> DisplayTemplate {
        DisplayTemplate::Detail
    }
    fn dolce_category_id(&self, _class: ClassId) -> u8 {
        0
    }
}

const ORDER: u32 = 0x0A1E_0001;
const POLYFILL: u32 = 0x7F0A_0001;
const ASSIGN: AlgebraRef = AlgebraRef { lens: POLYFILL, word: 0 };
const ACCUMULATE: AlgebraRef = AlgebraRef { lens: POLYFILL, word: 1 };

fn store() -> BindStore {
    let mut s = BindStore::new();
    s.declare_algebra(POLYFILL, SchemaRev(1), Extent::DR64_CUBE, vec![0, 0, 2, 2]).unwrap();
    let schema = ClassSchema { schema_rev: SchemaRev(1), field_count: 4, extent: Extent::DR64_CUBE };
    let view = View {
        class: view_class(ORDER),
        fields: (0..4).map(|i| FieldRef::new(format!("urn:f{i}"), format!("f{i}"))).collect(),
    };
    let m = MethodBinding {
        id: MethodId(10),
        sig_rev: SigRev(1),
        name: "m10".into(),
        on: WideFieldMask::from_positions(&[0]),
        when: Some(Guard::new(SetExpr::eq_u32(1, 1), Logic::Kleene)),
        reads: WideFieldMask::from_positions(&[0, 1]),
        effects: vec![
            Effect { target: 2, algebra: ASSIGN, args: vec![] },
            Effect { target: 3, algebra: ACCUMULATE, args: vec![] },
        ],
        population: Population::Distinct,
        truth: Truth::ThreeValued,
        demand: ValueDemand::Values,
    };
    s.register(&view, ORDER, schema, vec![m]).unwrap();
    s
}

fn digest() -> u128 {
    store().method_ref(ORDER, MethodId(10)).unwrap().stamp.binding()
}

#[test]
fn f32_ref_from_another_store_is_refused() {
    let s1 = store();
    let s2 = store(); // same binding, built again: what a restarted process holds
    let r1 = s1.method_ref(ORDER, MethodId(10)).unwrap();
    let r2 = s2.method_ref(ORDER, MethodId(10)).unwrap();
    assert_eq!(r1.stamp.binding(), r2.stamp.binding(), "same digest");
    println!("F32 S2.admit(ref from S1) = {:?}", s2.admit(&r1).err());
    assert_eq!(s2.admit(&r1).unwrap_err(), Refusal::ForeignStore { class: ORDER });
}

#[test]
fn f32_control_same_store_admits() {
    let s1 = store();
    let r1 = s1.method_ref(ORDER, MethodId(10)).unwrap();
    assert!(s1.admit(&r1).is_ok());
}

/// Child half of the cross-process check: prints the digest when asked.
#[test]
fn f32_print_digest_child() {
    if std::env::var("D2R_F32_CHILD").is_ok() {
        println!("DIGEST={:032x}", digest());
    }
}

#[test]
fn f32_digest_equal_across_two_processes() {
    let run = || {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["f32_print_digest_child", "--exact", "--nocapture", "--test-threads=1"])
            .env("D2R_F32_CHILD", "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.split("DIGEST=").nth(1).map(|t| t[..32].to_owned()).expect("child printed digest")
    };
    let (a, b) = (run(), run());
    println!("F32 digest process A {a}, process B {b}, this process {:032x}", digest());
    assert_eq!(a, b);
    assert_eq!(a, format!("{:032x}", digest()));
}
