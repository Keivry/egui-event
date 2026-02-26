//! # AppDispatcher — mixed pure and app-aware pipelines
//!
//! Demonstrates [`AppDispatcher<App>`]: a synchronous dispatcher that routes
//! events to either a pure [`Pipeline`] or an [`AppPipeline`], decided per
//! event ID at registration time.
//!
//! The example models a task manager:
//!
//! | Event | Slot | What it does |
//! |---|---|---|
//! | `EV_SANITIZE` | `AppPipeline` | Trims whitespace, then appends the task to `App::tasks` |
//! | `EV_ADD_TASK` | `AppPipeline` | Appends a pre-sanitised task to `App::tasks` |
//! | `EV_COMPLETE`  | `AppPipeline` | Marks a task completed by index |
//! | `EV_NORMALIZE` | Pure `Pipeline` | Lowercases the task name (pure transformation) |
//!
//! Run with:
//! ```text
//! cargo run --example 12_app_dispatcher
//! ```

use {
    egui_event::{
        AppDispatcher,
        AppPipeline,
        Flow,
        Pipeline,
        basic_event::BasicEvent,
        fn_process::FnProcess,
        try_extract,
    },
    egui_event_macros::AppProcess,
};

// ── Event IDs ─────────────────────────────────────────────────────────────────

const EV_SANITIZE: u64 = 1; // app pipeline: trim then push task
const EV_ADD_TASK: u64 = 2; // app pipeline: push pre-sanitised task
const EV_COMPLETE: u64 = 3; // app pipeline: mark task done by index
const EV_NORMALIZE: u64 = 4; // pure pipeline: lowercase task name → production

// ── App state ─────────────────────────────────────────────────────────────────

#[derive(Debug, Default)]
struct TaskApp {
    tasks: Vec<String>,
    completed: Vec<usize>,
}

// ── Named AppProcess stages ───────────────────────────────────────────────────

/// All app-aware stages for the task manager, expressed as a single enum.
///
/// - `SanitizeAndAdd` — trims whitespace then appends the task.
/// - `AddTask`        — appends a pre-sanitised task directly.
/// - `CompleteTask`   — marks a task completed by index, then passes on for audit.
/// - `AuditComplete`  — prints an audit line after a task is marked complete.
#[derive(Debug, AppProcess)]
#[app_process(TaskApp)]
enum TaskStages {
    /// Trims whitespace from the event's string payload, then appends it as a new task.
    #[process(|app: &mut TaskApp, ev| {
        let trimmed = try_extract!(ev.data(), str)
            .unwrap_or("")
            .trim()
            .to_owned();
        app.tasks.push(trimmed);
        Flow::Drop // consumed by app state — no production needed
    })]
    SanitizeAndAdd,

    /// Appends the event's string payload as a new task.
    #[process(|app: &mut TaskApp, ev| {
        let name = try_extract!(ev.data(), str).unwrap_or("").to_owned();
        app.tasks.push(name);
        Flow::Drop // consumed by app state — no production needed
    })]
    AddTask,

    /// Marks the task at the given index as completed.
    #[process(|app: &mut TaskApp, ev| {
        if let Some(&idx) = try_extract!(ev.data(), usize)
            && idx < app.tasks.len()
        {
            app.completed.push(idx);
        }
        Flow::Continue(ev) // pass on for audit log stage
    })]
    CompleteTask,

    /// Prints an audit line for the completed task.
    #[process(|app: &mut TaskApp, ev| {
        if let Some(&idx) = try_extract!(ev.data(), usize)
            && idx < app.tasks.len()
        {
            println!("[audit] completed: '{}'", app.tasks[idx]);
        }
        Flow::Drop // audit log written — no production needed
    })]
    AuditComplete,
}

// ── Main ──────────────────────────────────────────────────────────────────────

fn main() {
    let mut d: AppDispatcher<TaskApp> = AppDispatcher::new();

    // ── App pipeline: sanitise (trim) then add task ───────────────────────
    let mut sanitize_pipeline: AppPipeline<TaskApp> = AppPipeline::new();
    sanitize_pipeline.add_stage(Box::new(TaskStages::SanitizeAndAdd));
    d.register_app(EV_SANITIZE, sanitize_pipeline);

    // ── App pipeline: add pre-sanitised task ─────────────────────────────
    let mut add_pipeline: AppPipeline<TaskApp> = AppPipeline::new();
    add_pipeline.add_stage(Box::new(TaskStages::AddTask));
    d.register_app(EV_ADD_TASK, add_pipeline);

    // ── App pipeline: complete task ───────────────────────────────────────
    let mut complete_pipeline: AppPipeline<TaskApp> = AppPipeline::new();
    complete_pipeline.add_stage(Box::new(TaskStages::CompleteTask));
    complete_pipeline.add_stage(Box::new(TaskStages::AuditComplete));
    d.register_app(EV_COMPLETE, complete_pipeline);

    // ── Pure pipeline: lowercase task name ───────────────────────────────
    // Demonstrates that pure Pipeline slots coexist with AppPipeline slots.
    let mut normalize = Pipeline::new();
    normalize.add_stage(Box::new(FnProcess::new(|ev| {
        let lower = try_extract!(ev.data(), str).unwrap_or("").to_lowercase();
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), lower)))
    })));
    d.register(EV_NORMALIZE, normalize);

    let mut app = TaskApp::default();

    // ── Emit events ───────────────────────────────────────────────────────

    // These go through the app sanitize pipeline: whitespace is trimmed and
    // the task is appended to app.tasks in one stage.
    d.emit(Box::new(BasicEvent::new(EV_SANITIZE, "  Buy milk  ")));
    d.emit(Box::new(BasicEvent::new(EV_SANITIZE, "  Write tests  ")));
    d.emit(Box::new(BasicEvent::new(EV_SANITIZE, "  Ship it  ")));

    // Directly add a pre-sanitised task
    d.emit(Box::new(BasicEvent::new(EV_ADD_TASK, "Read the docs")));

    // Mark task 1 ("Write tests") as completed
    d.emit(Box::new(BasicEvent::new(EV_COMPLETE, 1_usize)));

    // Emit a pure-pipeline event — result goes to productions, not app
    d.emit(Box::new(BasicEvent::new(EV_NORMALIZE, "HELLO WORLD")));

    // Single run() call processes all pending events in order
    d.run(&mut app);

    println!("\n── Tasks ──");
    for (i, task) in app.tasks.iter().enumerate() {
        let done = if app.completed.contains(&i) {
            "✓"
        } else {
            " "
        };
        println!("  [{done}] {task}");
    }

    println!("\n── Productions (from pure pipelines) ──");
    let prods = d.take_productions();
    for ev in &prods {
        let text = try_extract!(ev.data(), str).unwrap_or("?");
        println!("  id={} data={:?}", ev.id(), text);
    }

    // ── Assertions ────────────────────────────────────────────────────────

    assert_eq!(
        app.tasks,
        ["Buy milk", "Write tests", "Ship it", "Read the docs"]
    );
    assert_eq!(app.completed, [1]);

    // The pure EV_NORMALIZE pipeline emitted a production
    assert_eq!(prods.len(), 1);
    assert_eq!(prods[0].id(), EV_NORMALIZE);
    assert_eq!(try_extract!(prods[0].data(), str), Some("hello world"));

    // ── Registration introspection ────────────────────────────────────────

    assert!(d.has_app_pipeline(EV_SANITIZE));
    assert!(!d.has_pure_pipeline(EV_SANITIZE));
    assert!(d.has_app_pipeline(EV_ADD_TASK));
    assert!(!d.has_pure_pipeline(EV_ADD_TASK));
    assert!(d.has_pure_pipeline(EV_NORMALIZE));
    assert!(!d.has_app_pipeline(EV_NORMALIZE));

    // Replacing a slot
    d.register(EV_SANITIZE, Pipeline::new()); // overwrites the app slot with a pure slot
    assert!(d.has_pure_pipeline(EV_SANITIZE));
    assert!(!d.has_app_pipeline(EV_SANITIZE));

    d.unregister(EV_SANITIZE);
    assert!(!d.has_pipeline(EV_SANITIZE));

    println!("\n12_app_dispatcher: all assertions passed ✓");
}
