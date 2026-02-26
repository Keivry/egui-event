//! # egui Counter App
//!
//! The simplest egui integration example:
//!
//! * The UI layer only emits events (`Dispatcher::emit`) — **never mutates state directly**.
//! * All business logic lives in `Pipeline` stages: increment, decrement, reset.
//! * Each frame calls `dispatcher.run()` + `take_productions()` at the top of `update()`, then
//!   applies the results to the `counter` field.
//!
//! ```text
//! cargo run --example 06_egui_counter
//! ```

use {
    eframe::egui,
    egui_event::{
        DataType,
        Dispatcher,
        EventPayload,
        Flow,
        Pipeline,
        basic_event::BasicEvent,
        fn_process::FnProcess,
        try_extract,
    },
};

// ── Event IDs ──────────────────────────────────────────────────────────────
const EV_INCREMENT: u64 = 1;
const EV_DECREMENT: u64 = 2;
const EV_RESET: u64 = 3;

// ── App state ──────────────────────────────────────────────────────────────
struct CounterApp {
    counter: i32,
    step: i32,
    dispatcher: Dispatcher,
}

impl CounterApp {
    fn new() -> Self {
        let mut dispatcher = Dispatcher::new();

        // +step
        let mut inc = Pipeline::new();
        inc.add_stage(Box::new(FnProcess::new(|ev| {
            let elems = ev.data().as_slice().unwrap();
            let current = try_extract!(&elems[0], i32).copied().unwrap_or(0);
            let step = try_extract!(&elems[1], i32).copied().unwrap_or(1);
            Flow::Continue(Box::new(BasicEvent::new(EV_INCREMENT, current + step)))
        })));
        dispatcher.register(EV_INCREMENT, inc);

        // -step
        let mut dec = Pipeline::new();
        dec.add_stage(Box::new(FnProcess::new(|ev| {
            let elems = ev.data().as_slice().unwrap();
            let current = try_extract!(&elems[0], i32).copied().unwrap_or(0);
            let step = try_extract!(&elems[1], i32).copied().unwrap_or(1);
            Flow::Continue(Box::new(BasicEvent::new(EV_DECREMENT, current - step)))
        })));
        dispatcher.register(EV_DECREMENT, dec);

        // Reset to 0
        let mut rst = Pipeline::new();
        rst.add_stage(Box::new(FnProcess::new(|ev| {
            Flow::Continue(Box::new(BasicEvent::new(ev.id(), 0_i32)))
        })));
        dispatcher.register(EV_RESET, rst);

        Self {
            counter: 0,
            step: 1,
            dispatcher,
        }
    }
}

impl eframe::App for CounterApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ── 1. Process queue — apply all productions for this frame ─────────
        self.dispatcher.run();
        for ev in self.dispatcher.take_productions() {
            match ev.id() {
                EV_INCREMENT | EV_DECREMENT => {
                    if let Some(v) = try_extract!(ev.data(), i32) {
                        self.counter = *v;
                    }
                }
                EV_RESET => self.counter = 0,
                _ => {}
            }
        }

        // ── 2. Render UI — emit new events ──────────────────────────────────
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);

                ui.heading("egui-event Counter");
                ui.add_space(20.0);

                // Current value
                ui.label(
                    egui::RichText::new(format!("{}", self.counter))
                        .size(64.0)
                        .strong(),
                );
                ui.add_space(20.0);

                // Step size control
                ui.horizontal(|ui| {
                    ui.label("Step:");
                    ui.add(egui::DragValue::new(&mut self.step).range(1..=100));
                });
                ui.add_space(12.0);

                // Action buttons
                ui.horizontal(|ui| {
                    if ui.button("➖ Dec").clicked() {
                        self.dispatcher.emit(Box::new(BasicEvent::new(
                            EV_DECREMENT,
                            (self.counter, self.step),
                        )));
                    }
                    if ui.button("🔄 Reset").clicked() {
                        self.dispatcher
                            .emit(Box::new(BasicEvent::new(EV_RESET, DataType::None)));
                    }
                    if ui.button("➕ Inc").clicked() {
                        self.dispatcher.emit(Box::new(BasicEvent::new(
                            EV_INCREMENT,
                            (self.counter, self.step),
                        )));
                    }
                });
            });
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([320.0, 280.0]),
        ..Default::default()
    };
    eframe::run_native(
        "egui-event Counter",
        options,
        Box::new(|_cc| Ok(Box::new(CounterApp::new()))),
    )
}
