//! # egui derive(Event) Enum-Driven App
//!
//! Demonstrates using a `#[derive(Event)]` enum to drive the entire UI event system:
//!
//! * Each variant of `AppEvent` automatically gets a compile-time ID constant (FNV-1a hash).
//! * `AppEvent::AdminReset` uses `#[event_id(999)]` to specify an explicit ID.
//! * Each ID registers an independent Pipeline; all state-update logic lives in the Pipeline.
//! * The UI only emits events and never directly mutates state fields.
//!
//! ```text
//! cargo run --example 10_egui_derive_event --features macros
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
    egui_event_macros::Event,
};

// ── Derived event enum ────────────────────────────────────────────────────────────────
//
// Generated constants:
//   AppEvent::THEME_TOGGLED_ID
//   AppEvent::FONT_SIZE_CHANGED_ID
//   AppEvent::TITLE_CHANGED_ID
//   AppEvent::COUNTER_STEP_ID
//   AppEvent::ADMIN_RESET_ID  (= 999, explicit)
#[derive(Clone, Debug, Event)]
pub enum AppEvent {
    /// Toggle dark/light theme (payload: bool — true = dark)
    ThemeToggled(bool),
    /// Font size changed (payload: f32)
    FontSizeChanged(f32),
    /// Window title changed (payload: String)
    TitleChanged(String),
    /// Counter step (payload: i32 — step amount)
    CounterStep(i32),
    /// Admin reset (explicit ID = 999)
    #[event_id(999)]
    AdminReset,
}

// ── App state ──────────────────────────────────────────────────────────────────
struct DeriveApp {
    dark_mode: bool,
    font_size: f32,
    title: String,
    counter: i32,
    step: i32,
    dispatcher: Dispatcher,
}

impl DeriveApp {
    fn new() -> Self {
        let mut dispatcher = Dispatcher::new();

        // ── ThemeToggled ─────────────────────────────────────────────────────
        let mut theme_p = Pipeline::new();
        theme_p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
        dispatcher.register(AppEvent::THEME_TOGGLED_ID, theme_p);

        // ── FontSizeChanged ──────────────────────────────────────────────────
        let mut font_p = Pipeline::new();
        font_p.add_stage(Box::new(FnProcess::new(|ev| {
            let size = try_extract!(ev.data(), f32).copied().unwrap_or(14.0);
            let clamped = size.clamp(8.0, 32.0);
            Flow::Continue(Box::new(BasicEvent::new(ev.id(), clamped)))
        })));
        dispatcher.register(AppEvent::FONT_SIZE_CHANGED_ID, font_p);

        // ── TitleChanged ─────────────────────────────────────────────────────
        let mut title_p = Pipeline::new();
        title_p.add_stage(Box::new(FnProcess::new(|ev| {
            // Trim leading/trailing whitespace
            let trimmed = try_extract!(ev.data(), str).unwrap_or("").trim().to_owned();
            if trimmed.is_empty() {
                Flow::Drop
            } else {
                Flow::Continue(Box::new(BasicEvent::new(ev.id(), trimmed)))
            }
        })));
        dispatcher.register(AppEvent::TITLE_CHANGED_ID, title_p);

        // ── CounterStep ──────────────────────────────────────────────────────
        let mut counter_p = Pipeline::new();
        counter_p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
        dispatcher.register(AppEvent::COUNTER_STEP_ID, counter_p);

        // ── AdminReset (ID = 999) ────────────────────────────────────────────
        let mut reset_p = Pipeline::new();
        reset_p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
        dispatcher.register(AppEvent::ADMIN_RESET_ID, reset_p);

        Self {
            dark_mode: false,
            font_size: 14.0,
            title: "egui-event derive(Event) Demo".to_owned(),
            counter: 0,
            step: 1,
            dispatcher,
        }
    }
}

impl eframe::App for DeriveApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ── 1. Process queue — apply all productions for this frame ─────────────────
        self.dispatcher.run();
        for ev in self.dispatcher.take_productions() {
            match ev.id() {
                AppEvent::THEME_TOGGLED_ID => {
                    if let Some(v) = try_extract!(ev.data(), bool) {
                        self.dark_mode = *v;
                        ctx.set_visuals(if self.dark_mode {
                            egui::Visuals::dark()
                        } else {
                            egui::Visuals::light()
                        });
                    }
                }
                AppEvent::FONT_SIZE_CHANGED_ID => {
                    if let Some(v) = try_extract!(ev.data(), f32) {
                        self.font_size = *v;
                    }
                }
                AppEvent::TITLE_CHANGED_ID => {
                    if let Some(v) = try_extract!(ev.data(), str) {
                        self.title = v.to_owned();
                    }
                }
                AppEvent::COUNTER_STEP_ID => {
                    if let Some(v) = try_extract!(ev.data(), i32) {
                        self.counter += v;
                    }
                }
                AppEvent::ADMIN_RESET_ID => {
                    self.dark_mode = false;
                    self.font_size = 14.0;
                    self.title = "egui-event derive(Event) Demo".to_owned();
                    self.counter = 0;
                    self.step = 1;
                    ctx.set_visuals(egui::Visuals::light());
                }
                _ => {}
            }
        }

        // ── 2. Render UI — emit new events ─────────────────────────────────────────
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                ui.label(
                    egui::RichText::new(&self.title)
                        .size(self.font_size + 6.0)
                        .strong(),
                );
                ui.add_space(16.0);
                ui.separator();
                ui.add_space(12.0);
            });

            egui::Grid::new("settings_grid")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    // Theme toggle
                    ui.label("Dark mode:");
                    let mut dm = self.dark_mode;
                    if ui.checkbox(&mut dm, "").changed() {
                        self.dispatcher
                            .emit(Box::new(BasicEvent::new(AppEvent::THEME_TOGGLED_ID, dm)));
                    }
                    ui.end_row();

                    // Font size
                    ui.label("Font size:");
                    let mut fs = self.font_size;
                    let slider = egui::Slider::new(&mut fs, 8.0_f32..=32.0).suffix("px");
                    if ui.add(slider).changed() {
                        self.dispatcher.emit(Box::new(BasicEvent::new(
                            AppEvent::FONT_SIZE_CHANGED_ID,
                            fs,
                        )));
                    }
                    ui.end_row();

                    // Title edit
                    ui.label("Title:");
                    let mut title_buf = self.title.clone();
                    if ui
                        .add(egui::TextEdit::singleline(&mut title_buf).desired_width(220.0))
                        .lost_focus()
                    {
                        self.dispatcher.emit(Box::new(BasicEvent::new(
                            AppEvent::TITLE_CHANGED_ID,
                            title_buf,
                        )));
                    }
                    ui.end_row();

                    // Counter
                    ui.label(format!("Counter ({}):", self.counter));
                    ui.horizontal(|ui| {
                        if ui.button("➖").clicked() {
                            self.dispatcher.emit(Box::new(BasicEvent::new(
                                AppEvent::COUNTER_STEP_ID,
                                -self.step,
                            )));
                        }
                        ui.add(
                            egui::DragValue::new(&mut self.step)
                                .range(1..=10)
                                .prefix("step "),
                        );
                        if ui.button("➕").clicked() {
                            self.dispatcher.emit(Box::new(BasicEvent::new(
                                AppEvent::COUNTER_STEP_ID,
                                self.step,
                            )));
                        }
                    });
                    ui.end_row();
                });

            ui.add_space(16.0);
            ui.separator();
            ui.add_space(8.0);

            // Admin reset (uses the variant with explicit ID = 999)
            ui.horizontal(|ui| {
                if ui
                    .button(
                        egui::RichText::new("\u{1f525} Admin Reset (ID=999)")
                            .color(egui::Color32::from_rgb(239, 68, 68)),
                    )
                    .clicked()
                {
                    self.dispatcher.emit(Box::new(BasicEvent::new(
                        AppEvent::ADMIN_RESET_ID,
                        egui_event::DataType::None,
                    )));
                }
                ui.label(
                    egui::RichText::new(format!(
                        "AppEvent::ADMIN_RESET_ID = {}",
                        AppEvent::ADMIN_RESET_ID
                    ))
                    .weak()
                    .small(),
                );
            });
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([520.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "egui-event derive(Event) Demo",
        options,
        Box::new(|_cc| Ok(Box::new(DeriveApp::new()))),
    )
}
