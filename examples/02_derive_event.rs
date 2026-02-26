//! # `#[derive(Event)]` macro
//!
//! Shows how to use the procedural macro to eliminate boilerplate:
//!
//! * A plain struct gets a single `EVENT_ID` constant (FNV-1a hash of the type name).
//! * An enum gets one `*_ID` constant per variant (`CamelCase` → `SCREAMING_SNAKE_CASE_ID`).
//! * Explicit IDs override the default hash via `#[event_id(N)]`.
//!
//! Run with:
//! ```text
//! cargo run --example 02_derive_event --features macros
//! ```

use {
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

// ── Derived struct event ─────────────────────────────────────────────────────

/// A login attempt carrying the username.
///
/// `LoginEvent::EVENT_ID` is computed at compile time from the FNV-1a hash of
/// `"LoginEvent"`.  The macro also implements the `Event` trait so the struct
/// can be boxed and dispatched directly — no `BasicEvent` wrapper required.
#[derive(Clone, Debug, Event)]
pub struct LoginEvent {
    pub username: String,
}

// ── Derived enum event ────────────────────────────────────────────────────────

/// UI actions with one pipeline registration per variant.
///
/// Generated constants:
/// | Variant         | Constant                       |
/// |-----------------|-------------------------------|
/// | `ButtonClicked` | `UiAction::BUTTON_CLICKED_ID` |
/// | `SliderMoved`   | `UiAction::SLIDER_MOVED_ID`   |
/// | `AdminReset`    | `UiAction::ADMIN_RESET_ID`    |
#[derive(Clone, Debug, Event)]
pub enum UiAction {
    ButtonClicked(String),
    SliderMoved(f32),
    /// Explicit ID — useful when the value must be stable across renames.
    #[event_id(999)]
    AdminReset,
}

fn main() {
    // Verify that compile-time constants are what we expect.
    println!("LoginEvent::EVENT_ID          = {}", LoginEvent::EVENT_ID);
    println!(
        "UiAction::BUTTON_CLICKED_ID   = {}",
        UiAction::BUTTON_CLICKED_ID
    );
    println!(
        "UiAction::SLIDER_MOVED_ID     = {}",
        UiAction::SLIDER_MOVED_ID
    );
    println!(
        "UiAction::ADMIN_RESET_ID      = {}",
        UiAction::ADMIN_RESET_ID
    );

    // All IDs must be distinct.
    let all_ids = [
        LoginEvent::EVENT_ID,
        UiAction::BUTTON_CLICKED_ID,
        UiAction::SLIDER_MOVED_ID,
        UiAction::ADMIN_RESET_ID,
    ];
    let mut seen = std::collections::HashSet::new();
    for id in all_ids {
        assert!(seen.insert(id), "ID collision detected: {id}");
    }

    // The explicit #[event_id(999)] must be respected.
    assert_eq!(
        UiAction::ADMIN_RESET_ID,
        999,
        "explicit event_id attribute not honoured"
    );

    // ── Wire up a dispatcher ─────────────────────────────────────────────────

    let mut dispatcher = Dispatcher::new();

    // Pipeline for LoginEvent: echo the username as a production.
    let mut login_pipeline = Pipeline::new();
    login_pipeline.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
    dispatcher.register(LoginEvent::EVENT_ID, login_pipeline);

    // Pipeline for ButtonClicked: echo the button label.
    let mut click_pipeline = Pipeline::new();
    click_pipeline.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
    dispatcher.register(UiAction::BUTTON_CLICKED_ID, click_pipeline);

    // Pipeline for SliderMoved: clamp the f32 to [0.0, 1.0].
    let mut slider_pipeline = Pipeline::new();
    slider_pipeline.add_stage(Box::new(FnProcess::new(|ev| {
        let val = try_extract!(ev.data(), f32).copied().unwrap_or(0.0);
        let clamped = val.clamp(0.0, 1.0);
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), clamped)))
    })));
    dispatcher.register(UiAction::SLIDER_MOVED_ID, slider_pipeline);

    // ── Emit derived events ──────────────────────────────────────────────────

    // Struct event — dispatched directly (derive implements `Event`).
    dispatcher.emit_sync(Box::new(LoginEvent {
        username: "alice".into(),
    }));

    // Enum events — each variant carries a different payload; wrap in BasicEvent
    // using the generated ID constant so the right pipeline fires.
    dispatcher.emit(Box::new(BasicEvent::new(
        UiAction::BUTTON_CLICKED_ID,
        "Save".to_string(),
    )));
    dispatcher.emit(Box::new(BasicEvent::new(
        UiAction::SLIDER_MOVED_ID,
        1.5_f32, // out-of-range — pipeline will clamp to 1.0
    )));
    dispatcher.run();

    // ── Consume productions ──────────────────────────────────────────────────

    let prods = dispatcher.take_productions();
    assert_eq!(
        prods.len(),
        3,
        "expected 3 productions (login + button + slider)"
    );

    for ev in &prods {
        match ev.id() {
            LoginEvent::EVENT_ID => {
                // The derived Event impl stores the struct; downcast to LoginEvent.
                let login = ev
                    .data()
                    .as_any()
                    .downcast_ref::<LoginEvent>()
                    .expect("LoginEvent payload");
                println!("Login production  → username = {:?}", login.username);
                assert_eq!(login.username, "alice");
            }
            UiAction::BUTTON_CLICKED_ID => {
                let label = try_extract!(ev.data(), str).unwrap_or("<none>");
                println!("Button production → label = {:?}", label);
                assert_eq!(label, "Save");
            }
            UiAction::SLIDER_MOVED_ID => {
                let val = try_extract!(ev.data(), f32).copied().unwrap_or(0.0);
                println!("Slider production → value = {val}");
                assert!(
                    (val - 1.0).abs() < f32::EPSILON,
                    "expected clamped value 1.0"
                );
            }
            other => panic!("unexpected production id {other}"),
        }
    }

    println!("02_derive_event: all assertions passed ✓");
}
