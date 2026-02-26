//! # App-aware pipeline: AppProcess + AppPipeline
//!
//! Demonstrates how to use [`AppProcess<App>`] when pipeline stages need to
//! mutate application state directly — without going through the
//! `productions → match` loop.
//!
//! The example models a simple shopping cart:
//!
//! | Stage             | Responsibility                            |
//! |-------------------|-------------------------------------------|
//! | `ValidateStock`   | Drop the event if the item is out of stock|
//! | `FnAppProcess`    | Add item to cart via closure              |
//! | `AuditLogger`     | Append a log entry to `App`               |
//!
//! Run with:
//! ```text
//! cargo run --example 11_app_process
//! ```

use egui_event::{
    AppPipeline,
    AppProcess,
    Event,
    Flow,
    app_process::FnAppProcess,
    basic_event::BasicEvent,
    try_extract,
};

// ── Application state ─────────────────────────────────────────────────────────

#[derive(Debug, Default)]
struct ShoppingApp {
    cart: Vec<String>,
    audit_log: Vec<String>,
    stock: std::collections::HashMap<String, u32>,
}

impl ShoppingApp {
    fn new() -> Self {
        let mut stock = std::collections::HashMap::new();
        stock.insert("apple".into(), 10);
        stock.insert("banana".into(), 0); // out of stock
        stock.insert("cherry".into(), 5);
        Self {
            stock,
            ..Default::default()
        }
    }
}

const ADD_TO_CART: u64 = 1;

// ── Stage 1: validate stock (named struct) ────────────────────────────────────

/// Drops the event when the requested item has zero stock.
#[derive(Debug)]
struct ValidateStock;

impl AppProcess<ShoppingApp> for ValidateStock {
    fn process(&self, app: &mut ShoppingApp, source: Box<dyn Event>) -> Flow {
        let item = try_extract!(source.data(), str).unwrap_or("");
        let in_stock = app.stock.get(item).copied().unwrap_or(0) > 0;
        if in_stock {
            Flow::Continue(source)
        } else {
            println!("[ValidateStock] '{}' out of stock — dropping", item);
            Flow::Drop
        }
    }
}

// ── Stage 3: audit logger (named struct) ──────────────────────────────────────

/// Appends a human-readable entry to the app's audit log.
#[derive(Debug)]
struct AuditLogger;

impl AppProcess<ShoppingApp> for AuditLogger {
    fn process(&self, app: &mut ShoppingApp, source: Box<dyn Event>) -> Flow {
        let item = try_extract!(source.data(), str).unwrap_or("?");
        app.audit_log.push(format!("added '{item}' to cart"));
        Flow::Continue(source)
    }
}

// ── Main ──────────────────────────────────────────────────────────────────────

fn main() {
    // Build the pipeline. Stages run left-to-right.
    let mut pipeline: AppPipeline<ShoppingApp> = AppPipeline::new();

    // Stage 1: validate stock (named struct)
    pipeline.add_stage(Box::new(ValidateStock));

    // Stage 2: add item to cart (closure via FnAppProcess)
    pipeline.add_stage(Box::new(FnAppProcess::new(|app: &mut ShoppingApp, ev| {
        let item = try_extract!(ev.data(), str).unwrap_or("").to_owned();
        app.cart.push(item);
        Flow::Continue(ev)
    })));

    // Stage 3: audit log (named struct)
    pipeline.add_stage(Box::new(AuditLogger));

    let mut app = ShoppingApp::new();

    let items = ["apple", "banana", "cherry", "apple"];
    for item in items {
        let ev = Box::new(BasicEvent::new(ADD_TO_CART, item.to_owned()));
        let flow = pipeline.run(&mut app, ev);
        match flow {
            Flow::Continue(_) | Flow::Break(_) => println!("[Main] '{}' processed ✓", item),
            Flow::Drop => println!("[Main] '{}' dropped ✓", item),
        }
    }

    println!("\n── Final state ──");
    println!("Cart       : {:?}", app.cart);
    println!("Audit log  : {:?}", app.audit_log);

    assert_eq!(app.cart, ["apple", "cherry", "apple"]);
    assert_eq!(app.audit_log.len(), 3);
    assert_eq!(
        app.audit_log,
        [
            "added 'apple' to cart",
            "added 'cherry' to cart",
            "added 'apple' to cart",
        ]
    );

    // ── Nesting: AppPipeline implements AppProcess ────────────────────────────

    println!("\n── Nested pipeline ──");

    let mut inner: AppPipeline<ShoppingApp> = AppPipeline::new();
    inner.add_stage(Box::new(FnAppProcess::new(|app: &mut ShoppingApp, ev| {
        let item = try_extract!(ev.data(), str).unwrap_or("").to_owned();
        app.audit_log.push(format!("inner-stage: '{item}'"));
        Flow::Continue(ev)
    })));

    let mut outer: AppPipeline<ShoppingApp> = AppPipeline::new();
    outer.add_stage(Box::new(inner)); // AppPipeline implements AppProcess

    let ev = Box::new(BasicEvent::new(ADD_TO_CART, "grape".to_owned()));
    let _ = outer.run(&mut app, ev);
    assert!(app.audit_log.last().unwrap().contains("grape"));
    println!("Nested pipeline ✓ — log: {:?}", app.audit_log.last());

    println!("\n11_app_process: all assertions passed ✓");
}
