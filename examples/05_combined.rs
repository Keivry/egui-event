// SPDX-License-Identifier: MIT OR Apache-2.0

//! Example 05: Dispatcher<S> + Signals<S> — combined pattern
//!
//! Demonstrates the two-layer architecture for egui apps:
//!
//!  ┌─ egui UI ──────────────────────────────────────────────────────────────────────┐
//!  │  User clicks “Add”                                                     │
//!  │      └─► registry.send(AddTask { ... })          ← buffered            │
//!  └──────────────────────────────────────────────────────────────────────┘
//!                               │  next frame
//!                               ▼
//!  ┌─ Dispatcher ──────────────────────────────────────────────────────────────────────┐
//!  │  dispatcher.dispatch(&mut state, &registry)                            │
//!  │      └─► AppState::on_add_task():                                      │
//!  │              state.tasks.push(...)              ← mutate state         │
//!  │              state.notify_tasks_changed()       ← fire signal          │
//!  └──────────────────────────────────────────────────────────────────────┘
//!                               │  synchronously, still inside dispatch()
//!                               ▼
//!  ┌─ Signals ────────────────────────────────────────────────────────────────────────┐
//!  │  observer A: state.done_count = tasks.filter(done).count()             │
//!  │  observer B: state.status     = “2 / 5 completed”  ← reads A’s result │
//!  └─────────────────────────────────────────────────────────────────┘
//!
//! Key insight:
//!   Dispatcher     = UI → logic      (deferred,  once per frame, never misses)
//!   Signals        = logic → reactive (immediate, inside handler, no buffer)
//!
//! Run: cargo run --example 05_combined

use {
    eframe::egui,
    egui_event::{Dispatcher, Event, EventRegistry, Signals},
    std::mem,
};

// ── Buffered UI events (sent from egui, processed by Dispatcher) ──────────────

/// User wants to add a new task.
struct AddTask {
    text: String,
}
impl Event for AddTask {}

/// User toggled the done-state of a task by id.
struct ToggleTask {
    id: usize,
}
impl Event for ToggleTask {}

/// User wants to remove all completed tasks.
struct ClearCompleted;
impl Event for ClearCompleted {}

// ── Immediate state signals (emitted from handlers via Signals) ────────────

/// Fired inside every handler that mutates the task list.
/// Reactive observers use it to re-derive stats and status text.
struct TasksChanged;
impl Event for TasksChanged {}

// ── Business state ────────────────────────────────────────────────────────────

#[derive(Default, Clone)]
struct Task {
    id: usize,
    text: String,
    done: bool,
}

struct AppState {
    tasks: Vec<Task>,
    next_id: usize,

    // Derived fields — always kept in sync by Signals observers.
    done_count: usize,
    status: String,

    // Reactive hub. Lives inside AppState so handlers can reach it via &mut self.
    //
    // Because `signals` is a field of AppState, calling signals.emit(self, …)
    // would create a simultaneous &mut self.signals + &mut self borrow conflict.
    // Solution: mem::take() — move signals out, emit (observers mutate self
    // freely), then move signals back. During emit, self.signals is the Default
    // (empty registry), so reentrancy through signals is a harmless no-op.
    signals: Signals<AppState>,
}

impl Default for AppState {
    fn default() -> Self {
        let mut signals = Signals::<AppState>::new();

        // Observer A — recount done tasks.
        // Registered FIRST so observer B can read the updated value.
        let _ = signals.observe(|s: &mut AppState, _: &TasksChanged| {
            s.done_count = s.tasks.iter().filter(|t| t.done).count();
        });

        // Observer B — rebuild the status string.
        // Reads done_count that observer A just updated; registration order
        // guarantees A always runs before B.
        let _ = signals.observe(|s: &mut AppState, _: &TasksChanged| {
            let total = s.tasks.len();
            let done = s.done_count;
            s.status = format!("{done} / {total} completed");
        });

        Self {
            tasks: Vec::new(),
            next_id: 0,
            done_count: 0,
            status: "0 / 0 completed".to_string(),
            signals,
        }
    }
}

impl AppState {
    /// Emit `TasksChanged` via the reactive hub.
    ///
    /// Uses `mem::take` to sidestep the borrow conflict:
    ///   - `sig` becomes a separate owned value, no longer behind `self`
    ///   - observers can freely receive `&mut self` during `emit()`
    ///   - we restore the registry afterward
    fn notify_tasks_changed(&mut self) {
        let mut sig = mem::take(&mut self.signals);
        sig.emit(self, &TasksChanged);
        self.signals = sig;
    }
}

// ── Dispatcher handlers (called once per frame via Dispatcher::dispatch) ──────

impl AppState {
    fn on_add_task(&mut self, e: &AddTask) {
        let text = e.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.tasks.push(Task {
            id: self.next_id,
            text,
            done: false,
        });
        self.next_id += 1;
        self.notify_tasks_changed(); // ← immediately re-derives done_count + status
    }

    fn on_toggle_task(&mut self, e: &ToggleTask) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == e.id) {
            task.done = !task.done;
        }
        self.notify_tasks_changed();
    }

    fn on_clear_completed(&mut self, _: &ClearCompleted) {
        self.tasks.retain(|t| !t.done);
        self.notify_tasks_changed();
    }
}

// ── eframe App ─────────────────────────────────────────────────────────────────────

struct MyApp {
    // Three independent fields → split-field borrow allows:
    //   self.dispatcher.dispatch(&mut self.state, &self.registry)  ← no conflict
    registry: EventRegistry,
    dispatcher: Dispatcher<AppState>,
    state: AppState,

    input: String, // UI-only; not business logic
}

impl MyApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let registry = EventRegistry::new();
        let mut dispatcher = Dispatcher::<AppState>::new();
        let _ = dispatcher.on(&registry, AppState::on_add_task);
        let _ = dispatcher.on(&registry, AppState::on_toggle_task);
        let _ = dispatcher.on(&registry, AppState::on_clear_completed);

        Self {
            registry,
            dispatcher,
            state: AppState::default(),
            input: String::new(),
        }
    }
}

impl eframe::App for MyApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ① Expire events older than 2 frames (double-buffer swap).
        self.registry.update();

        // ② Process all buffered events → handlers → reactive signals.
        //
        //    After this line:
        //      state.tasks       reflects all AddTask / ToggleTask / ClearCompleted
        //      state.done_count  re-derived synchronously by observer A
        //      state.status      re-built  synchronously by observer B
        //
        //    One-frame delay between UI send and handler execution is intentional
        //    and imperceptible at 60 fps (~16 ms).
        self.dispatcher.dispatch(&mut self.state, &self.registry);

        // ③ Render UI. Interactions send new events — buffered for next frame.
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Task Tracker");

            // status is always current because reactive observers updated it
            // synchronously during dispatch(), before this render step.
            ui.label(&self.state.status);
            ui.separator();

            // ── Input row ──────────────────────────────────────────────────────────────
            ui.horizontal(|ui| {
                let response = ui.text_edit_singleline(&mut self.input);
                let submitted = ui.button("Add").clicked()
                    || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if submitted && !self.input.trim().is_empty() {
                    self.registry.send(AddTask {
                        text: self.input.clone(),
                    });
                    self.input.clear();
                    response.request_focus();
                }
            });

            ui.separator();

            // ── Task list ─────────────────────────────────────────────────────────────
            // Snapshot id/text/done to release &self.state before we need
            // &mut self.registry below.
            let snapshots: Vec<(usize, String, bool)> = self
                .state
                .tasks
                .iter()
                .map(|t| (t.id, t.text.clone(), t.done))
                .collect();

            for (id, text, done) in snapshots {
                ui.horizontal(|ui| {
                    let mut checked = done;
                    if ui.checkbox(&mut checked, &text).changed() {
                        // Buffered — processed next frame by on_toggle_task().
                        self.registry.send(ToggleTask { id });
                    }
                });
            }

            ui.separator();

            let has_done = self.state.done_count > 0;
            if ui
                .add_enabled(has_done, egui::Button::new("Clear completed"))
                .clicked()
            {
                self.registry.send(ClearCompleted);
            }
        });
    }
}

// ── Entry point ───────────────────────────────────────────────────────────────────────────

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([360.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Task Tracker — Dispatcher + Signals",
        options,
        Box::new(|cc| Ok(Box::new(MyApp::new(cc)))),
    )
}
