//! D2-R11 §10.5: capture, retention for retry, and adoption, at one copy.
//!
//! The question (EXO-552, coordination `3bafad59`): if a cycle's bytes are
//! captured once into an owned buffer that Arrow adopts (`Buffer::from_vec`),
//! can the writer keep those exact bytes for a retry after an ambiguous commit
//! without a second payload copy, and do they stay the captured bytes when the
//! owner keeps mutating its lanes afterwards?
//!
//! What this measures: bytes allocated (a counting global allocator, on this
//! thread, only around the measured step) and buffer addresses. It does not
//! measure bytes copied, storage size or throughput, and it runs no Lance
//! write. It says nothing about when a capture may lawfully happen or which
//! generation its bytes belong to: those are §10.5's open questions.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use arrow_array::{Array, FixedSizeBinaryArray, RecordBatch};
use arrow_schema::{DataType, Field, Schema};

struct Counting;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static BYTES: Cell<u64> = const { Cell::new(0) };
}

fn note(n: usize) {
    let _ = ON.try_with(|on| {
        if on.get() {
            let _ = BYTES.try_with(|b| b.set(b.get() + n as u64));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size.saturating_sub(layout.size()));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn measure<R>(f: impl FnOnce() -> R) -> (R, u64) {
    BYTES.with(|b| b.set(0));
    ON.with(|on| on.set(true));
    let r = f();
    ON.with(|on| on.set(false));
    (r, BYTES.with(|b| b.get()))
}

const CAST: usize = 512;
const ROWS: usize = 1024;

/// The owner's lanes: `ROWS` dirty rows of 512 bytes, row `i` filled with `i`.
fn owner() -> Vec<u8> {
    (0..ROWS).flat_map(|i| [(i % 251) as u8; CAST]).collect()
}

fn schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![Field::new(
        "payload",
        DataType::FixedSizeBinary(CAST as i32),
        false,
    )]))
}

fn adopt(schema: &Arc<Schema>, capture: Vec<u8>) -> RecordBatch {
    let col = FixedSizeBinaryArray::new(CAST as i32, arrow_buffer::Buffer::from_vec(capture), None);
    RecordBatch::try_new(schema.clone(), vec![Arc::new(col)]).unwrap()
}

fn payload_ptr(b: &RecordBatch) -> *const u8 {
    let col = b.column(0).as_any().downcast_ref::<FixedSizeBinaryArray>().unwrap();
    col.value_data().as_ptr()
}

/// G1. One capture, adopted, then retained for a retry.
///
/// FAILS IF: the capture is not one payload-sized allocation; adoption
/// allocates payload bytes; the retained batch is a payload copy (more than
/// one cast of allocation, or a different buffer address); or the retained
/// bytes change when the owner mutates its lanes after the capture.
#[test]
fn g1_capture_once_retain_without_copy() {
    let mut lanes = owner();
    let payload = (ROWS * CAST) as u64;

    // The capture: the one copy out of the owner's `&mut` regime.
    let (capture, cap_bytes) = measure(|| lanes.clone());
    // Adoption: the captured allocation becomes the column.
    let before = capture.as_ptr();
    let schema = schema();
    let (batch, adopt_bytes) = measure(|| adopt(&schema, capture));
    // Retention for a retry: what `seal_cycle`'s R1 cache would hold.
    let (retained, keep_bytes) = measure(|| batch.clone());

    // The owner keeps mutating in place after the capture (fire-and-forget).
    for b in lanes.iter_mut() {
        *b = b.wrapping_add(1);
    }

    println!(
        "payload={payload} capture={cap_bytes} adopt={adopt_bytes} retain={keep_bytes}"
    );
    assert_eq!(cap_bytes, payload, "the capture is one payload-sized copy");
    assert!(adopt_bytes < CAST as u64, "adoption allocates no payload bytes");
    assert_eq!(payload_ptr(&batch), before, "adoption keeps the capture's allocation");
    assert!(keep_bytes < CAST as u64, "retention allocates no payload bytes");
    assert_eq!(payload_ptr(&retained), payload_ptr(&batch), "retention shares the buffer");

    // The retained bytes are the captured generation, not the owner's later state.
    drop(batch);
    let col = retained.column(0).as_any().downcast_ref::<FixedSizeBinaryArray>().unwrap();
    for i in [0usize, 1, ROWS / 2, ROWS - 1] {
        assert_eq!(col.value(i), &[(i % 251) as u8; CAST][..], "row {i} is as captured");
        assert_ne!(col.value(i), &lanes[i * CAST..(i + 1) * CAST], "row {i} is not the live lane");
    }
}

/// G0. The counter sees a payload copy when one is made (can-it-fire).
///
/// FAILS IF: a deep copy of the adopted column's bytes is not visible to the
/// counter, or lands at the same address.
#[test]
fn g0_the_counter_sees_a_copy() {
    let batch = adopt(&schema(), owner());
    let (copied, bytes) = measure(|| {
        let col = batch.column(0).as_any().downcast_ref::<FixedSizeBinaryArray>().unwrap();
        arrow_buffer::Buffer::from_slice_ref(col.value_data())
    });
    assert!(bytes >= (ROWS * CAST) as u64, "a deep copy is counted: {bytes}");
    assert_ne!(copied.as_ptr(), payload_ptr(&batch), "a deep copy has its own buffer");
}
