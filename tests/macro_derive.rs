#![allow(dead_code)]

use {egui_event::Event, egui_event_macros::Event as DeriveEvent};

// ── Struct derive ───────────────────────────────────────────────────────────

#[derive(DeriveEvent)]
struct SimpleEvent;

#[derive(DeriveEvent)]
struct FieldEvent {
    _name: String,
    _count: i32,
}

#[derive(DeriveEvent)]
struct TupleEvent(String);

#[derive(DeriveEvent)]
struct GenericEvent<T: Send + Sync + 'static> {
    _inner: T,
}

// ── Enum derive ─────────────────────────────────────────────────────────────

#[derive(DeriveEvent)]
enum Action {
    Click,
    Move(f32, f32),
    Resize { _width: u32, _height: u32 },
}

#[derive(DeriveEvent)]
enum GenericAction<T: Send + Sync + 'static> {
    Payload(T),
    Empty,
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[test]
fn struct_impl_event() {
    fn assert_event<T: Event>() {}
    assert_event::<SimpleEvent>();
    assert_event::<FieldEvent>();
    assert_event::<TupleEvent>();
}

#[test]
fn generic_struct_impl_event() {
    fn assert_event<T: Event>() {}
    assert_event::<GenericEvent<i32>>();
    assert_event::<GenericEvent<String>>();
}

#[test]
fn enum_impl_event() {
    fn assert_event<T: Event>() {}
    assert_event::<Action>();
}

#[test]
fn generic_enum_impl_event() {
    fn assert_event<T: Event>() {}
    assert_event::<GenericAction<i32>>();
}

#[test]
fn derived_events_are_send_sync() {
    fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<SimpleEvent>();
    assert_send_sync::<Action>();
    assert_send_sync::<GenericEvent<u64>>();
    assert_send_sync::<GenericAction<String>>();
}

#[test]
fn derived_event_works_with_events_storage() {
    use egui_event::{EventReader, Events};

    let mut events = Events::<Action>::new();
    let mut reader = EventReader::<Action>::new();

    events.send(Action::Click);
    events.send(Action::Move(1.0, 2.0));
    events.send(Action::Resize {
        _width: 800,
        _height: 600,
    });

    let collected: Vec<&Action> = reader.read(&events).collect();
    assert_eq!(collected.len(), 3);
}

// ── EventSet derive ─────────────────────────────────────────────────────────

use egui_event_macros::EventSet as DeriveEventSet;

#[derive(DeriveEventSet)]
pub enum AppAction {
    Login { username: String, password: String },
    Logout,
    ButtonClicked(String),
    SliderMoved(f32, f32),
}

#[derive(DeriveEventSet)]
pub enum UiEvent {
    WindowClosed,
    Resize { width: u32, height: u32 },
    KeyPressed(u32),
}

#[test]
fn event_set_variant_structs_implement_event() {
    fn assert_event<T: egui_event::Event>() {}
    // Variant structs
    assert_event::<AppActionLogin>();
    assert_event::<AppActionLogout>();
    assert_event::<AppActionButtonClicked>();
    assert_event::<AppActionSliderMoved>();
    // The enum itself also implements Event
    assert_event::<AppAction>();
}

#[test]
fn event_set_struct_naming_convention() {
    fn assert_event<T: egui_event::Event>() {}
    assert_event::<UiEventWindowClosed>();
    assert_event::<UiEventResize>();
    assert_event::<UiEventKeyPressed>();
    assert_event::<UiEvent>();
}

#[test]
fn event_set_from_conversions() {
    // Unit variant
    let ev: AppAction = AppActionLogout.into();
    assert!(matches!(ev, AppAction::Logout));

    // Named variant
    let ev: AppAction = AppActionLogin {
        username: "alice".to_string(),
        password: "secret".to_string(),
    }
    .into();
    assert!(matches!(ev, AppAction::Login { username, .. } if username == "alice"));

    // Single-field tuple variant
    let ev: AppAction = AppActionButtonClicked("btn".to_string()).into();
    assert!(matches!(ev, AppAction::ButtonClicked(s) if s == "btn"));

    // Multi-field tuple variant
    let ev: AppAction = AppActionSliderMoved(0.5, 1.0).into();
    assert!(matches!(ev, AppAction::SliderMoved(x, y) if x == 0.5 && y == 1.0));
}

#[test]
fn event_set_works_with_events_storage() {
    use egui_event::{EventReader, Events};

    // Each variant struct works as a standalone event in Events<T>
    let mut events = Events::<AppActionLogin>::new();
    let mut reader = EventReader::<AppActionLogin>::new();

    events.send(AppActionLogin {
        username: "bob".to_string(),
        password: "pass".to_string(),
    });
    let collected: Vec<&AppActionLogin> = reader.read(&events).collect();
    assert_eq!(collected.len(), 1);
    assert_eq!(collected[0].username, "bob");
}

#[test]
fn event_set_unit_struct_send() {
    use egui_event::{EventReader, Events};

    let mut events = Events::<AppActionLogout>::new();
    let mut reader = EventReader::<AppActionLogout>::new();

    events.send(AppActionLogout);
    let count = reader.read(&events).count();
    assert_eq!(count, 1);
}

#[test]
fn event_set_are_send_sync() {
    fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<AppActionLogin>();
    assert_send_sync::<AppActionLogout>();
    assert_send_sync::<AppActionButtonClicked>();
    assert_send_sync::<AppActionSliderMoved>();
}
