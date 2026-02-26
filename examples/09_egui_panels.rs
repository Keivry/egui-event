//! # egui Multi-Panel Routing App
//!
//! Demonstrates multi-panel routing: sidebar navigation + independent Pipeline per panel.
//!
//! * Left sidebar: three navigation buttons (Dashboard / Settings / Logs).
//! * Nav buttons emit `EV_NAV` events; the Pipeline switches the active panel.
//! * Dashboard panel: counter + "Refresh" button (`EV_DASHBOARD_REFRESH`).
//! * Settings panel: theme toggle + "Save" button (`EV_SETTINGS_SAVE`).
//! * Logs panel: scrollable log list + "Clear" button (`EV_LOG_CLEAR`).
//! * Different UI areas emit different event IDs, routed to different Pipelines independently.
//!
//! ```text
//! cargo run --example 09_egui_panels
//! ```

use {
    eframe::egui,
    egui_event::{
        DataType,
        Dispatcher,
        Flow,
        Pipeline,
        basic_event::BasicEvent,
        fn_process::FnProcess,
        try_extract,
    },
};

// ── Event IDs ──────────────────────────────────────────────────────────────────
const EV_NAV: u64 = 1;
const EV_DASHBOARD_REFRESH: u64 = 2;
const EV_SETTINGS_SAVE: u64 = 3;
const EV_LOG_CLEAR: u64 = 4;
const EV_LOG_APPEND: u64 = 5;

// ── Panel enum ──────────────────────────────────────────────────────────────────
#[derive(Clone, Copy, PartialEq, Debug)]
enum Panel {
    Dashboard = 0,
    Settings = 1,
    Logs = 2,
}

impl Panel {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Panel::Settings,
            2 => Panel::Logs,
            _ => Panel::Dashboard,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Panel::Dashboard => "\u{1f4ca} Dashboard",
            Panel::Settings => "\u{2699} Settings",
            Panel::Logs => "\u{1f4cb} Logs",
        }
    }
}

// ── App state ──────────────────────────────────────────────────────────────────
struct PanelApp {
    active: Panel,
    // Dashboard state
    counter: i32,
    last_refresh: String,
    // Settings state
    dark_mode: bool,
    font_size: f32,
    settings_saved: bool,
    // Logs state
    logs: Vec<String>,
    dispatcher: Dispatcher,
}

impl PanelApp {
    fn new() -> Self {
        let mut dispatcher = Dispatcher::new();

        // ── Navigation pipeline ─────────────────────────────────────────────────────
        let mut nav = Pipeline::new();
        nav.add_stage(Box::new(FnProcess::new(Flow::Continue)));
        dispatcher.register(EV_NAV, nav);

        // ── Dashboard refresh pipeline ──────────────────────────────────────────────
        let mut dash = Pipeline::new();
        dash.add_stage(Box::new(FnProcess::new(|ev| {
            let count = try_extract!(ev.data(), i32).copied().unwrap_or(0);
            let new_count = count + 1;
            Flow::Continue(Box::new(BasicEvent::new(EV_DASHBOARD_REFRESH, new_count)))
        })));
        dispatcher.register(EV_DASHBOARD_REFRESH, dash);

        // ── Settings save pipeline ────────────────────────────────────────────────────
        let mut settings = Pipeline::new();
        settings.add_stage(Box::new(FnProcess::new(Flow::Continue)));
        dispatcher.register(EV_SETTINGS_SAVE, settings);

        // ── Log append pipeline ──────────────────────────────────────────────────────
        let mut log_append = Pipeline::new();
        log_append.add_stage(Box::new(FnProcess::new(Flow::Continue)));
        dispatcher.register(EV_LOG_APPEND, log_append);

        // ── Log clear pipeline ────────────────────────────────────────────────────────
        let mut log_clear = Pipeline::new();
        log_clear.add_stage(Box::new(FnProcess::new(Flow::Continue)));
        dispatcher.register(EV_LOG_CLEAR, log_clear);

        Self {
            active: Panel::Dashboard,
            counter: 0,
            last_refresh: "(not yet refreshed)".to_owned(),
            dark_mode: false,
            font_size: 14.0,
            settings_saved: false,
            logs: vec!["Application started".to_owned()],
            dispatcher,
        }
    }
}

impl eframe::App for PanelApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ── 1. Process queue — apply all productions for this frame ─────────────────
        self.dispatcher.run();
        for ev in self.dispatcher.take_productions() {
            match ev.id() {
                EV_NAV => {
                    if let Some(panel_id) = try_extract!(ev.data(), u8) {
                        self.active = Panel::from_u8(*panel_id);
                        self.logs
                            .push(format!("Navigated to: {}", self.active.label()));
                    }
                }
                EV_DASHBOARD_REFRESH => {
                    if let Some(c) = try_extract!(ev.data(), i32) {
                        self.counter = *c;
                        let ts = format!("Refresh #{}", self.counter);
                        self.last_refresh = ts.clone();
                        self.logs.push(ts);
                    }
                }
                EV_SETTINGS_SAVE => {
                    self.settings_saved = true;
                    self.logs.push(format!(
                        "Settings saved: dark={}, font={}",
                        self.dark_mode, self.font_size
                    ));
                }
                EV_LOG_APPEND => {
                    if let Some(msg) = try_extract!(ev.data(), str) {
                        self.logs.push(msg.to_owned());
                    }
                }
                EV_LOG_CLEAR => {
                    self.logs.clear();
                    self.logs.push("Log cleared".to_owned());
                }
                _ => {}
            }
        }

        // ── 2. Sidebar navigation ───────────────────────────────────────────────────────
        egui::SidePanel::left("nav_panel")
            .exact_width(120.0)
            .show(ctx, |ui| {
                ui.add_space(20.0);
                ui.heading("Navigation");
                ui.add_space(12.0);
                for (id, panel) in [
                    (0u8, Panel::Dashboard),
                    (1, Panel::Settings),
                    (2, Panel::Logs),
                ] {
                    let selected = self.active == panel;
                    let btn = egui::Button::new(panel.label())
                        .selected(selected)
                        .min_size(egui::vec2(110.0, 30.0));
                    if ui.add(btn).clicked() && !selected {
                        self.dispatcher.emit(Box::new(BasicEvent::new(EV_NAV, id)));
                    }
                }
            });

        // ── 3. Main content area ────────────────────────────────────────────────────
        egui::CentralPanel::default().show(ctx, |ui| {
            match self.active {
                // ── Dashboard ────────────────────────────────────────────────────────────────
                Panel::Dashboard => {
                    ui.heading("\u{1f4ca} Dashboard");
                    ui.separator();
                    ui.add_space(12.0);
                    ui.label(format!("Refresh count: {}", self.counter));
                    ui.label(format!("Last refresh: {}", self.last_refresh));
                    ui.add_space(12.0);
                    if ui.button("\u{1f504} Refresh counter").clicked() {
                        self.dispatcher.emit(Box::new(BasicEvent::new(
                            EV_DASHBOARD_REFRESH,
                            self.counter,
                        )));
                    }
                }

                // ── Settings ──────────────────────────────────────────────────────────────────
                Panel::Settings => {
                    ui.heading("\u{2699} Settings");
                    ui.separator();
                    ui.add_space(12.0);
                    ui.checkbox(&mut self.dark_mode, "Dark mode");
                    ui.horizontal(|ui| {
                        ui.label("Font size:");
                        ui.add(egui::Slider::new(&mut self.font_size, 10.0..=24.0));
                    });
                    ui.add_space(12.0);
                    if ui.button("\u{1f4be} Save settings").clicked() {
                        self.settings_saved = false;
                        self.dispatcher
                            .emit(Box::new(BasicEvent::new(EV_SETTINGS_SAVE, DataType::None)));
                    }
                    if self.settings_saved {
                        ui.colored_label(egui::Color32::from_rgb(34, 197, 94), "\u{2705} Saved");
                    }
                }

                // ── Logs ──────────────────────────────────────────────────────────────────────
                Panel::Logs => {
                    ui.heading("\u{1f4cb} Logs");
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("\u{1f5d1} Clear").clicked() {
                            self.dispatcher
                                .emit(Box::new(BasicEvent::new(EV_LOG_CLEAR, DataType::None)));
                        }
                        if ui.button("\u{2795} Append test entry").clicked() {
                            self.dispatcher.emit(Box::new(BasicEvent::new(
                                EV_LOG_APPEND,
                                format!("Test log entry #{}", self.logs.len()),
                            )));
                        }
                    });
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for entry in &self.logs {
                                ui.label(entry);
                            }
                        });
                }
            }
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "egui-event Multi-Panel",
        options,
        Box::new(|_cc| Ok(Box::new(PanelApp::new()))),
    )
}
