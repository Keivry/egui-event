//! # egui Async Task App
//!
//! Demonstrates async background tasks (`emit_async`) integrated with the egui frame loop:
//!
//! * Click "Start task": dispatches via `Dispatcher::emit_async` to a background thread.
//! * The background Pipeline simulates heavy work (`thread::sleep`) and emits a result event.
//! * Each frame calls `dispatcher.poll_productions()` to move results into the sync queue.
//! * UI: button disabled while running + spinner; result shown on completion.
//! * Async productions arrive via an unbounded channel — no results are dropped.
//!
//! ```text
//! cargo run --example 08_egui_async_task
//! ```

use {
    eframe::egui,
    egui_event::{
        Dispatcher,
        Flow,
        Pipeline,
        basic_event::BasicEvent,
        fn_process::FnProcess,
        try_extract,
    },
    std::time::{Duration, Instant},
};

// ── Event IDs ──────────────────────────────────────────────────────────────────
const EV_START: u64 = 1;
const EV_DONE: u64 = 2;

// ── App state ──────────────────────────────────────────────────────────────────
struct AsyncTaskApp {
    input: String,
    running: bool,
    result: Option<String>,
    start_time: Option<Instant>,
    elapsed_label: String,
    dispatcher: Dispatcher,
}

impl AsyncTaskApp {
    fn new() -> Self {
        let mut dispatcher = Dispatcher::new();

        // ── Async task pipeline ─────────────────────────────────────────────────────
        // Note: the FnProcess closure runs on a background thread and may block.
        let mut task_pipeline = Pipeline::new();
        task_pipeline.add_stage(Box::new(FnProcess::new(|ev| {
            // Parse input value
            let input = try_extract!(ev.data(), str)
                .unwrap_or("0")
                .parse::<u64>()
                .unwrap_or(0);

            // Simulate heavy work: sleep for (1 + input % 3) seconds
            let secs = 1 + input % 3;
            std::thread::sleep(Duration::from_secs(secs));

            // Emit result
            let result = format!(
                "Done! input = {input}, elapsed \u{2248} {secs}s, square = {}",
                input * input
            );
            Flow::Continue(Box::new(BasicEvent::new(EV_DONE, result)))
        })));
        dispatcher.register(EV_START, task_pipeline);

        Self {
            input: "7".to_owned(),
            running: false,
            result: None,
            start_time: None,
            elapsed_label: String::new(),
            dispatcher,
        }
    }
}

impl eframe::App for AsyncTaskApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ── 1. Pull async results into the sync queue (non-blocking) ─────────────────
        self.dispatcher.poll_productions();
        self.dispatcher.run();

        // Update elapsed-time label
        if let Some(t) = self.start_time {
            self.elapsed_label = format!("elapsed {:.1}s \u{2026}", t.elapsed().as_secs_f32());
            // Keep repainting so the spinner / timer stays current
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        // ── 2. Apply event productions ──────────────────────────────────────────────────
        for ev in self.dispatcher.take_productions() {
            if ev.id() == EV_DONE {
                let msg = try_extract!(ev.data(), str)
                    .unwrap_or("(no result)")
                    .to_owned();
                self.result = Some(msg);
                self.running = false;
                self.start_time = None;
                self.elapsed_label.clear();
            }
        }

        // ── 3. Render UI — emit new events ─────────────────────────────────────────
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(30.0);
                ui.heading("egui-event Async Background Task");
                ui.add_space(20.0);

                ui.horizontal(|ui| {
                    ui.label("Input:");
                    ui.add_enabled(
                        !self.running,
                        egui::TextEdit::singleline(&mut self.input)
                            .desired_width(80.0)
                            .hint_text("integer"),
                    );

                    let btn = egui::Button::new("\u{1f680} Start task");
                    if ui.add_enabled(!self.running, btn).clicked() {
                        let payload = self.input.clone();
                        self.dispatcher
                            .emit_async(Box::new(BasicEvent::new(EV_START, payload)));
                        self.running = true;
                        self.start_time = Some(Instant::now());
                        self.result = None;
                    }
                });

                ui.add_space(16.0);

                if self.running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(&self.elapsed_label);
                    });
                }

                if let Some(res) = &self.result {
                    ui.add_space(8.0);
                    ui.colored_label(egui::Color32::from_rgb(34, 197, 94), res);
                }

                // Educational: show overflow counter
                // Show dropped events counter (events with no registered pipeline).
                let lost = self.dispatcher.dropped_events();
                if lost > 0 {
                    ui.add_space(12.0);
                    ui.colored_label(
                        egui::Color32::from_rgb(251, 191, 36),
                        format!("\u{26a0} dropped_events = {lost} (no pipeline registered for event ID)"),
                    );
                }

                ui.add_space(16.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(
                        "Tip: emit_async runs the Pipeline on a background thread, never blocking the egui frame loop.\n\
                        Call poll_productions() each frame to move results into the sync queue.",
                    )
                    .weak()
                    .small(),
                );
            });
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([480.0, 320.0]),
        ..Default::default()
    };
    eframe::run_native(
        "egui-event Async Task",
        options,
        Box::new(|_cc| Ok(Box::new(AsyncTaskApp::new()))),
    )
}
