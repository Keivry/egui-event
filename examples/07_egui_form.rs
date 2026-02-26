//! # egui Form Validation App
//!
//! Demonstrates a form-validation Pipeline:
//!
//! * On submit, emits `EV_SUBMIT` with a compound `(username, email)` payload.
//! * The pipeline has three stages: `TrimFields` → `ValidateNotEmpty` → `ValidateEmail`.
//! * Any stage that finds an error returns `Flow::Break` carrying an error message string.
//! * When all stages pass the final production carries a success message.
//! * Each frame reads productions and updates `FormState` for display.
//!
//! ```text
//! cargo run --example 07_egui_form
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

// ── Event IDs ──────────────────────────────────────────────────────────────────
const EV_SUBMIT: u64 = 1;
const EV_CLEAR: u64 = 2;

// ── Form state ──────────────────────────────────────────────────────────────────
#[derive(Default, Clone, PartialEq)]
enum FormState {
    #[default]
    Idle,
    Ok(String),
    Err(String),
}

struct FormApp {
    username: String,
    email: String,
    state: FormState,
    dispatcher: Dispatcher,
}

impl FormApp {
    fn new() -> Self {
        let mut dispatcher = Dispatcher::new();

        // ── Validation pipeline ─────────────────────────────────────────────────────────
        let mut pipeline = Pipeline::new();

        // Stage 1: trim leading/trailing whitespace
        pipeline.add_stage(Box::new(FnProcess::new(|ev| {
            let elems = ev.data().as_slice().unwrap();
            let user = try_extract!(&elems[0], str).unwrap_or("").trim().to_owned();
            let mail = try_extract!(&elems[1], str).unwrap_or("").trim().to_owned();
            Flow::Continue(Box::new(BasicEvent::new(
                EV_SUBMIT,
                DataType::from((user, mail)),
            )))
        })));

        // Stage 2: non-empty validation
        pipeline.add_stage(Box::new(FnProcess::new(|ev| {
            let elems = ev.data().as_slice().unwrap();
            let user = try_extract!(&elems[0], str).unwrap_or("");
            let mail = try_extract!(&elems[1], str).unwrap_or("");
            if user.is_empty() {
                return Flow::Break(Box::new(BasicEvent::new(
                    EV_SUBMIT,
                    "Username must not be empty".to_string(),
                )));
            }
            if mail.is_empty() {
                return Flow::Break(Box::new(BasicEvent::new(
                    EV_SUBMIT,
                    "Email must not be empty".to_string(),
                )));
            }
            Flow::Continue(ev)
        })));

        // Stage 3: email format check (requires '@' followed by '.')
        pipeline.add_stage(Box::new(FnProcess::new(|ev| {
            let elems = ev.data().as_slice().unwrap();
            let mail = try_extract!(&elems[1], str).unwrap_or("");
            let valid = mail
                .find('@')
                .and_then(|at| mail[at + 1..].find('.').map(|_| ()))
                .is_some();
            if valid {
                let user = try_extract!(&elems[0], str).unwrap_or("").to_owned();
                let mail_owned = mail.to_owned();
                Flow::Continue(Box::new(BasicEvent::new(
                    EV_SUBMIT,
                    format!("\u{2705} Submitted! user: {user}, email: {mail_owned}"),
                )))
            } else {
                Flow::Break(Box::new(BasicEvent::new(
                    EV_SUBMIT,
                    "Invalid email format (must contain @ and a domain suffix)".to_string(),
                )))
            }
        })));

        dispatcher.register(EV_SUBMIT, pipeline);

        // ── Clear pipeline ─────────────────────────────────────────────────────────
        let mut clear_pipeline = Pipeline::new();
        clear_pipeline.add_stage(Box::new(FnProcess::new(Flow::Continue)));
        dispatcher.register(EV_CLEAR, clear_pipeline);

        Self {
            username: String::new(),
            email: String::new(),
            state: FormState::Idle,
            dispatcher,
        }
    }
}

impl eframe::App for FormApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ── 1. Process queue — apply all productions for this frame ─────────────────
        self.dispatcher.run();
        for ev in self.dispatcher.take_productions() {
            match ev.id() {
                EV_SUBMIT => {
                    // Stage 3 success production is a String (success message)
                    // Stage 2/3 Break productions are also Strings (error messages)
                    // Distinguish by message prefix
                    if let Some(msg) = try_extract!(ev.data(), str) {
                        if msg.starts_with('\u{2705}') {
                            self.state = FormState::Ok(msg.to_owned());
                        } else {
                            self.state = FormState::Err(msg.to_owned());
                        }
                    }
                }
                EV_CLEAR => {
                    self.username.clear();
                    self.email.clear();
                    self.state = FormState::Idle;
                }
                _ => {}
            }
        }

        // ── 2. Render UI — emit new events ─────────────────────────────────────────
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(30.0);
                ui.heading("egui-event Form Validation");
                ui.add_space(20.0);

                egui::Grid::new("form_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Username:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.username)
                                .hint_text("enter username")
                                .desired_width(240.0),
                        );
                        ui.end_row();

                        ui.label("Email:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.email)
                                .hint_text("user@example.com")
                                .desired_width(240.0),
                        );
                        ui.end_row();
                    });

                ui.add_space(12.0);

                // Status banner
                match &self.state {
                    FormState::Idle => {}
                    FormState::Ok(msg) => {
                        ui.colored_label(egui::Color32::from_rgb(34, 197, 94), msg);
                    }
                    FormState::Err(msg) => {
                        ui.colored_label(egui::Color32::from_rgb(239, 68, 68), msg);
                    }
                }

                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    if ui.button("\u{2714} Submit").clicked() {
                        self.dispatcher.emit(Box::new(BasicEvent::new(
                            EV_SUBMIT,
                            (self.username.clone(), self.email.clone()),
                        )));
                    }
                    if ui.button("\u{1f5d1} Clear").clicked() {
                        self.dispatcher
                            .emit(Box::new(BasicEvent::new(EV_CLEAR, DataType::None)));
                    }
                });
            });
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([420.0, 280.0]),
        ..Default::default()
    };
    eframe::run_native(
        "egui-event Form Validation",
        options,
        Box::new(|_cc| Ok(Box::new(FormApp::new()))),
    )
}
