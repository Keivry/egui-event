// SPDX-License-Identifier: MIT OR Apache-2.0

// Example: Event A => eframe::App method routing via Dispatcher<S>
//
// Pattern:
//   UI button click  →  registry.send(Event)
//   dispatcher.dispatch(&mut state, &registry)  →  State::handler(&mut self, &Event)
//
// Key insight: registry, dispatcher and state are THREE separate fields,
// so Rust's split-field borrowing allows:
//   self.dispatcher.dispatch(&mut self.state, &self.registry)   ← compiles fine
//
// Run: cargo run --example 04_egui_app

use {
    eframe::egui,
    egui_event::{Dispatcher, Event, EventRegistry},
};

// ── Events ────────────────────────────────────────────────────────────────────

struct Increment(i32);
impl Event for Increment {}

struct Decrement(i32);
impl Event for Decrement {}

struct Reset;
impl Event for Reset {}

struct SetStep(i32);
impl Event for SetStep {}

// ── Business state ────────────────────────────────────────────────────────────
//
// AppState holds only business data — no egui or event infrastructure.
// Handlers are plain methods: fn(&mut self, &EventType).

struct AppState {
    counter: i32,
    step: i32,
    history: Vec<String>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            counter: 0,
            step: 1,
            history: Vec::new(),
        }
    }
}

impl AppState {
    // All three forms work as Dispatcher handlers:
    //   dispatcher.on(AppState::on_increment)  →  fn(&mut AppState, &Increment)

    fn on_increment(&mut self, event: &Increment) {
        self.counter += event.0;
        self.history
            .push(format!("+{} → {}", event.0, self.counter));
    }

    fn on_decrement(&mut self, event: &Decrement) {
        self.counter -= event.0;
        self.history
            .push(format!("-{} → {}", event.0, self.counter));
    }

    fn on_reset(&mut self, _event: &Reset) {
        self.counter = 0;
        self.history.push("reset → 0".to_string());
    }

    fn on_set_step(&mut self, event: &SetStep) { self.step = event.0; }
}

// ── eframe App ────────────────────────────────────────────────────────────────
//
// Three independent fields → no borrow conflict in dispatch().

struct MyApp {
    registry: EventRegistry,
    dispatcher: Dispatcher<AppState>,
    state: AppState,
}

impl MyApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let registry = EventRegistry::new();
        let mut dispatcher = Dispatcher::new();

        // Register handlers — Type::method form
        let _ = dispatcher.on(&registry, AppState::on_increment);
        let _ = dispatcher.on(&registry, AppState::on_decrement);
        let _ = dispatcher.on(&registry, AppState::on_reset);
        let _ = dispatcher.on(&registry, AppState::on_set_step);

        Self {
            registry,
            dispatcher,
            state: AppState::default(),
        }
    }
}

impl eframe::App for MyApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ① Swap double-buffers (expire events older than 2 frames)
        self.registry.update();

        // ② Route all pending events → AppState handlers
        //    Split-field borrow: &mut self.state + &self.registry — no conflict
        self.dispatcher.dispatch(&mut self.state, &self.registry);

        // ③ Build UI — send new events on interaction
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("egui-event Dispatcher Demo");
            ui.separator();

            ui.horizontal(|ui| {
                ui.label("Counter:");
                ui.heading(self.state.counter.to_string());
            });

            ui.separator();

            // Step control
            ui.horizontal(|ui| {
                ui.label("Step:");
                for &s in &[1, 5, 10] {
                    let selected = self.state.step == s;
                    if ui.selectable_label(selected, s.to_string()).clicked() && !selected {
                        self.registry.send(SetStep(s));
                    }
                }
            });

            ui.add_space(8.0);

            // Counter controls
            ui.horizontal(|ui| {
                if ui.button(format!("−{}", self.state.step)).clicked() {
                    self.registry.send(Decrement(self.state.step));
                }
                if ui.button(format!("+{}", self.state.step)).clicked() {
                    self.registry.send(Increment(self.state.step));
                }
                if ui.button("Reset").clicked() {
                    self.registry.send(Reset);
                }
            });

            ui.separator();
            ui.label("History (last 8):");

            let start = self.state.history.len().saturating_sub(8);
            for entry in &self.state.history[start..] {
                ui.label(entry);
            }
        });
    }
}

// ── Entry point ───────────────────────────────────────────────────────────────

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([320.0, 400.0]),
        ..Default::default()
    };

    eframe::run_native(
        "egui-event demo",
        options,
        Box::new(|cc| Ok(Box::new(MyApp::new(cc)))),
    )
}
