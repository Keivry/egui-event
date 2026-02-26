//! # Nested pipelines and `Complex` payloads
//!
//! Shows two advanced composition patterns:
//!
//! 1. **Nested pipeline as a stage** — a `Pipeline` is registered as a stage inside another
//!    `Pipeline`.  `Break` from the inner pipeline propagates outward, stopping the outer pipeline
//!    immediately.
//!
//! 2. **`Complex` payload routing** — a single dispatcher carries events whose payload is a 2-tuple
//!    `(module_id: u32, value: i64)`.  A router stage reads `module_id` and either continues (for
//!    known modules) or breaks early with an error event.
//!
//! Run with:
//! ```text
//! cargo run --example 05_nested_pipeline
//! ```

use egui_event::{
    DataType,
    Dispatcher,
    Event,
    EventPayload,
    Flow,
    Pipeline,
    Process,
    basic_event::BasicEvent,
    fn_process::FnProcess,
    try_extract,
};

const ROUTED_EVENT: u64 = 30;
const ERROR_EVENT: u64 = 31;

// ── Module IDs embedded in the payload ───────────────────────────────────────

const MODULE_MATH: u32 = 1;
const MODULE_AUDIT: u32 = 2;
// Module 3 is intentionally unregistered to trigger Break.

// ── Helper: extract (module_id, value) from a Complex payload ─────────────

fn extract_pair(event: &dyn Event) -> Option<(u32, i64)> {
    let slice = event.data().as_slice()?;
    if slice.len() != 2 {
        return None;
    }
    let module_id = try_extract!(&slice[0], u32).copied()?;
    let value = try_extract!(&slice[1], i64).copied()?;
    Some((module_id, value))
}

// ── Router stage: reads the module_id and decides whether to continue ──────

#[derive(Debug)]
struct ModuleRouter;

impl Process for ModuleRouter {
    fn process(&self, source: Box<dyn Event>) -> Flow {
        match extract_pair(source.as_ref()) {
            Some((MODULE_MATH, _)) | Some((MODULE_AUDIT, _)) => Flow::Continue(source),
            Some((unknown, _)) => {
                eprintln!("[ModuleRouter] unknown module {unknown} — breaking");
                Flow::Break(Box::new(BasicEvent::new(
                    ERROR_EVENT,
                    format!("unknown module {unknown}"),
                )))
            }
            None => {
                eprintln!("[ModuleRouter] unexpected payload shape — dropping");
                Flow::Drop
            }
        }
    }
}

// ── Sub-pipeline helper ───────────────────────────────────────────────────────

fn math_pipeline() -> Pipeline {
    let mut p = Pipeline::new();
    // Doubles the value component.
    p.add_stage(Box::new(FnProcess::new(|ev| {
        if let Some((module_id, value)) = extract_pair(ev.as_ref()) {
            let out: DataType = (module_id, value * 2_i64).into();
            Flow::Continue(Box::new(BasicEvent::new(ev.id(), out)))
        } else {
            Flow::Continue(ev)
        }
    })));
    p
}

fn audit_pipeline() -> Pipeline {
    let mut p = Pipeline::new();
    // Logs the value and passes unchanged.
    p.add_stage(Box::new(FnProcess::new(|ev| {
        if let Some((_mid, value)) = extract_pair(ev.as_ref()) {
            println!("[Audit] recording value: {value}");
        }
        Flow::Continue(ev)
    })));
    p
}

// ── Dispatch stage: routes to the right sub-pipeline ─────────────────────────

/// Wraps two sub-pipelines and dispatches based on `module_id`.
#[derive(Debug)]
struct ModuleDispatcher {
    math: Pipeline,
    audit: Pipeline,
}

impl Process for ModuleDispatcher {
    fn process(&self, source: Box<dyn Event>) -> Flow {
        let module_id = extract_pair(source.as_ref()).map(|(id, _)| id).unwrap_or(0);
        match module_id {
            MODULE_MATH => self.math.process(source),
            MODULE_AUDIT => self.audit.process(source),
            _ => Flow::Drop,
        }
    }
}

// ── Main ─────────────────────────────────────────────────────────────────────

fn main() {
    let mut dispatcher = Dispatcher::new();

    // Outer pipeline: [Router] → [ModuleDispatcher]
    let mut outer = Pipeline::new();
    outer.add_stage(Box::new(ModuleRouter));
    outer.add_stage(Box::new(ModuleDispatcher {
        math: math_pipeline(),
        audit: audit_pipeline(),
    }));
    dispatcher.register(ROUTED_EVENT, outer);

    // An error production pipeline — just pass through.
    let mut err_pipeline = Pipeline::new();
    err_pipeline.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    dispatcher.register(ERROR_EVENT, err_pipeline);

    // ── Test cases ────────────────────────────────────────────────────────────

    // 1. Math event: module=1, value=21 → should produce value=42.
    dispatcher.emit(Box::new(BasicEvent::new(
        ROUTED_EVENT,
        (MODULE_MATH, 21_i64),
    )));

    // 2. Audit event: module=2, value=99 → should produce value=99 unchanged.
    dispatcher.emit(Box::new(BasicEvent::new(
        ROUTED_EVENT,
        (MODULE_AUDIT, 99_i64),
    )));

    // 3. Unknown module: should produce an ERROR_EVENT (from Break in the outer pipeline).
    dispatcher.emit(Box::new(BasicEvent::new(ROUTED_EVENT, (3_u32, 0_i64))));

    dispatcher.run();

    let prods = dispatcher.take_productions();
    assert_eq!(
        prods.len(),
        3,
        "expected 3 productions, got {}",
        prods.len()
    );

    let mut math_ok = false;
    let mut audit_ok = false;
    let mut error_ok = false;

    for ev in &prods {
        match ev.id() {
            ROUTED_EVENT => {
                if let Some((mid, val)) = extract_pair(ev.as_ref()) {
                    match mid {
                        MODULE_MATH => {
                            println!("[Math] result = {val}");
                            assert_eq!(val, 42, "math pipeline should double 21 → 42");
                            math_ok = true;
                        }
                        MODULE_AUDIT => {
                            println!("[Audit] result = {val}");
                            assert_eq!(val, 99, "audit pipeline should be pass-through");
                            audit_ok = true;
                        }
                        other => panic!("unexpected module id {other}"),
                    }
                }
            }
            ERROR_EVENT => {
                let msg = try_extract!(ev.data(), str).unwrap_or("<none>");
                println!("[Error] {msg}");
                assert!(
                    msg.contains("unknown module"),
                    "error message should mention module"
                );
                error_ok = true;
            }
            other => panic!("unexpected event id {other}"),
        }
    }

    assert!(math_ok, "math production missing");
    assert!(audit_ok, "audit production missing");
    assert!(error_ok, "error production missing");

    println!("05_nested_pipeline: all assertions passed ✓");
}
