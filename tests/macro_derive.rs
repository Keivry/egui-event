//! Tests for the `#[derive(Event)]` proc-macro.

use {
    egui_event::{Event, EventId},
    egui_event_macros::Event,
};

// ── Struct derive ──────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Event)]
struct LoginEvent {
    pub username: String,
}

#[test]
fn derive_struct_has_stable_id() {
    let ev = LoginEvent {
        username: "alice".to_string(),
    };
    // FNV-1a of "LoginEvent" — must be stable across compilations.
    let expected_id: EventId = {
        const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const FNV_PRIME: u64 = 0x0000_0001_0000_01b3;
        let mut h = FNV_OFFSET;
        for b in b"LoginEvent" {
            h ^= *b as u64;
            h = h.wrapping_mul(FNV_PRIME);
        }
        h
    };
    assert_eq!(ev.id(), expected_id);
}

#[test]
fn derive_struct_data_returns_self_via_any() {
    let ev = LoginEvent {
        username: "bob".to_string(),
    };
    // data() returns &dyn EventPayload; as_any() must downcast to LoginEvent.
    let extracted = ev.data().as_any().downcast_ref::<LoginEvent>();
    assert_eq!(extracted, Some(&ev));
}

#[test]
fn derive_struct_try_extract_works() {
    let ev = LoginEvent {
        username: "carol".to_string(),
    };
    let got = egui_event::try_extract!(ev.data(), LoginEvent);
    assert_eq!(got, Some(&ev));
}

// ── Struct with explicit #[event_id] ──────────────────────────────────────────────────────

#[derive(Clone, Event)]
#[event_id(1234)]
struct ExplicitIdEvent;

#[test]
fn derive_struct_explicit_event_id() {
    let ev = ExplicitIdEvent;
    assert_eq!(ev.id(), 1234);
}

// ── Enum derive ───────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Event)]
enum UiAction {
    ButtonClicked(String),
    SliderMoved(f32),
    #[event_id(999)]
    AdminReset,
}

fn fnv1a_of(s: &[u8]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0001_0000_01b3;
    let mut h = FNV_OFFSET;
    for b in s {
        h ^= *b as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

#[test]
fn derive_enum_variant_ids_are_qualified() {
    let clicked = UiAction::ButtonClicked("ok".to_string());
    let moved = UiAction::SliderMoved(0.5);
    let reset = UiAction::AdminReset;

    assert_eq!(clicked.id(), fnv1a_of(b"UiAction::ButtonClicked"));
    assert_eq!(moved.id(), fnv1a_of(b"UiAction::SliderMoved"));
    assert_eq!(reset.id(), 999);
}

#[test]
fn derive_enum_explicit_id_overrides_hash() {
    let reset = UiAction::AdminReset;
    assert_eq!(reset.id(), 999);
}

#[test]
fn derive_enum_data_returns_self_via_any() {
    // All variants: data() returns &self (the enum), not the inner field.
    let ev = UiAction::ButtonClicked("x".to_string());
    let got = ev.data().as_any().downcast_ref::<UiAction>();
    assert_eq!(got, Some(&ev));
}

#[test]
fn derive_enum_data_unit_variant_is_self() {
    // Unit variants: data() returns &self (the enum), not &().
    let ev = UiAction::AdminReset;
    let got = egui_event::try_extract!(ev.data(), UiAction);
    assert!(matches!(got, Some(UiAction::AdminReset)));
}

#[test]
fn derive_enum_data_single_field_returns_enum() {
    // Single-field variant: data() returns &UiAction (whole enum), not &f32.
    // EventPayload is sealed; inner types like f32 cannot implement it.
    let ev = UiAction::SliderMoved(1.0);
    let got = egui_event::try_extract!(ev.data(), UiAction);
    assert!(matches!(got, Some(UiAction::SliderMoved(_))));
}

// ── Send + Sync bounds ──────────────────────────────────────────────────────────────────────────

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn derive_types_are_send_sync() {
    assert_send_sync::<LoginEvent>();
    assert_send_sync::<UiAction>();
}

// ── Generic struct derive ───────────────────────────────────────────────────

#[derive(Clone, Event)]
struct Wrapper<T: Send + Sync + 'static> {
    pub inner: T,
}

#[test]
fn derive_generic_struct_has_event_impl() {
    let ev = Wrapper { inner: 42_i32 };
    // Must satisfy Send + Sync + Event
    fn assert_event<E: egui_event::Event + Send + Sync>() {}
    assert_event::<Wrapper<i32>>();
    // id() must be stable FNV-1a hash of "Wrapper"
    let expected_id: egui_event::EventId = {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in b"Wrapper" {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0000_0001_0000_01b3);
        }
        h
    };
    assert_eq!(ev.id(), expected_id);
}

#[test]
fn derive_generic_struct_try_extract_works() {
    let ev = Wrapper { inner: "hello" };
    let got = egui_event::try_extract!(ev.data(), Wrapper<&str>);
    assert!(got.is_some());
    assert_eq!(got.unwrap().inner, "hello");
}

// ── Non-Clone type can still derive Event ──────────────────────────────────

/// A type that intentionally does NOT implement Clone.
/// Previously the derive macro would add a `Clone` bound to generic params,
/// which would have prevented this from compiling.
#[derive(Event)]
struct NonCloneEvent {
    pub value: i32,
}

#[test]
fn derive_non_clone_struct_compiles_and_works() {
    let ev = NonCloneEvent { value: 7 };
    // Must be Event, Send, Sync — but NOT required to be Clone
    fn assert_event<E: egui_event::Event + Send + Sync>() {}
    assert_event::<NonCloneEvent>();
    assert_eq!(
        ev.data()
            .as_any()
            .downcast_ref::<NonCloneEvent>()
            .unwrap()
            .value,
        7
    );
}

// ── Associated constants (EVENT_ID for structs / variant *_ID for enums) ────────────────────────

#[test]
fn derive_struct_event_id_const_matches_instance() {
    // EVENT_ID must equal the value returned by id() on any instance.
    let ev = LoginEvent {
        username: "dave".to_string(),
    };
    assert_eq!(LoginEvent::EVENT_ID, ev.id());
}

#[test]
fn derive_struct_explicit_event_id_const() {
    // Explicit #[event_id(1234)] must be reflected in the associated constant.
    assert_eq!(ExplicitIdEvent::EVENT_ID, 1234);
    assert_eq!(ExplicitIdEvent::EVENT_ID, ExplicitIdEvent.id());
}

#[test]
fn derive_enum_variant_consts_match_instance_ids() {
    // Each VARIANT_ID const must equal the id() of an instance of that variant.
    assert_eq!(
        UiAction::BUTTON_CLICKED_ID,
        UiAction::ButtonClicked("x".to_string()).id()
    );
    assert_eq!(UiAction::SLIDER_MOVED_ID, UiAction::SliderMoved(0.0).id());
    assert_eq!(UiAction::ADMIN_RESET_ID, UiAction::AdminReset.id());
}

#[test]
fn derive_enum_explicit_id_in_const() {
    // Explicit #[event_id(999)] on AdminReset must appear in the associated constant.
    assert_eq!(UiAction::ADMIN_RESET_ID, 999);
}

#[test]
fn derive_enum_consts_are_distinct() {
    // All three variant constants must be different values.
    assert_ne!(UiAction::BUTTON_CLICKED_ID, UiAction::SLIDER_MOVED_ID);
    assert_ne!(UiAction::SLIDER_MOVED_ID, UiAction::ADMIN_RESET_ID);
    assert_ne!(UiAction::BUTTON_CLICKED_ID, UiAction::ADMIN_RESET_ID);
}

#[test]
fn derive_struct_const_usable_in_match() {
    // Demonstrate the idiomatic usage: register / match without manual `const`.
    let id: EventId = LoginEvent {
        username: String::new(),
    }
    .id();
    let matched = matches!(id, LoginEvent::EVENT_ID);
    assert!(matched);
}

// ── #[derive(Process)] ──────────────────────────────────────────────────────

use {
    egui_event::{Flow, Process, basic_event::BasicEvent},
    egui_event_macros::Process as DeriveProcess,
};

fn passthrough(ev: Box<dyn egui_event::Event>) -> Flow { Flow::Continue(ev) }

fn double_i32(ev: Box<dyn egui_event::Event>) -> Flow {
    let val = egui_event::try_extract!(ev.data(), i32)
        .copied()
        .unwrap_or(0);
    Flow::Continue(Box::new(BasicEvent::new(ev.id(), val * 2)))
}

fn negate_i32(ev: Box<dyn egui_event::Event>) -> Flow {
    let val = egui_event::try_extract!(ev.data(), i32)
        .copied()
        .unwrap_or(0);
    Flow::Continue(Box::new(BasicEvent::new(ev.id(), -val)))
}

#[derive(Debug, DeriveProcess)]
enum FilterStages {
    #[process(passthrough)]
    Passthrough,
    #[process(double_i32)]
    Double,
}

#[test]
fn derive_process_enum_impl_dispatches_to_fn() {
    let result = FilterStages::Double.process(Box::new(BasicEvent::new(1, 5_i32)));
    match result {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(10));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
}

#[test]
fn derive_process_passthrough_variant() {
    let result = FilterStages::Passthrough.process(Box::new(BasicEvent::new(1, 42_i32)));
    match result {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(42));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
}

#[test]
fn derive_process_enum_is_send_sync_debug() {
    fn assert_send_sync_debug<T: Send + Sync + std::fmt::Debug>() {}
    assert_send_sync_debug::<FilterStages>();
}

#[test]
fn derive_process_multiple_variants() {
    #[derive(Debug, DeriveProcess)]
    enum Stages {
        #[process(double_i32)]
        Double,
        #[process(negate_i32)]
        Negate,
    }

    fn assert_process<T: Process>() {}
    assert_process::<Stages>();

    let r1 = Stages::Double.process(Box::new(BasicEvent::new(1, 3_i32)));
    let r2 = Stages::Negate.process(Box::new(BasicEvent::new(1, 3_i32)));
    match r1 {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(6));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
    match r2 {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(-3));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
}

// ── #[derive(AppProcess)] ────────────────────────────────────────────────────

use {egui_event::app_process::AppProcess, egui_event_macros::AppProcess as DeriveAppProcess};

#[derive(Debug, Default)]
struct Counter {
    value: i32,
}

fn inc(app: &mut Counter, ev: Box<dyn egui_event::Event>) -> Flow {
    app.value += 1;
    Flow::Continue(ev)
}

fn add_ten(app: &mut Counter, ev: Box<dyn egui_event::Event>) -> Flow {
    app.value += 10;
    Flow::Continue(ev)
}

fn reset(app: &mut Counter, ev: Box<dyn egui_event::Event>) -> Flow {
    app.value = 0;
    Flow::Continue(ev)
}

#[derive(Debug, DeriveAppProcess)]
#[app_process(Counter)]
enum CounterStages {
    #[process(inc)]
    Increment,
    #[process(add_ten)]
    AddTen,
}

#[test]
fn derive_app_process_enum_impl_dispatches_to_fn() {
    let mut counter = Counter::default();
    let result =
        CounterStages::Increment.process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert!(matches!(result, Flow::Continue(_)));
    assert_eq!(counter.value, 1);
}

#[test]
fn derive_app_process_add_ten_variant() {
    let mut counter = Counter { value: 5 };
    let result = CounterStages::AddTen.process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert!(matches!(result, Flow::Continue(_)));
    assert_eq!(counter.value, 15);
}

#[test]
fn derive_app_process_enum_is_debug() {
    fn assert_debug<T: std::fmt::Debug>() {}
    assert_debug::<CounterStages>();
}

#[test]
fn derive_app_process_multiple_variants() {
    #[derive(Debug, DeriveAppProcess)]
    #[app_process(Counter)]
    enum AppStages {
        #[process(inc)]
        Inc,
        #[process(reset)]
        Reset,
    }

    fn assert_app_process<T: AppProcess<Counter>>() {}
    assert_app_process::<AppStages>();

    let mut counter = Counter { value: 3 };
    AppStages::Inc.process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert_eq!(counter.value, 4);
    AppStages::Reset.process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert_eq!(counter.value, 0);
}

// ── #[derive(Process)] 带字段变体 ────────────────────────────────────────────

// Tuple variant handler: fields are passed by reference before source.
fn clamp_i32(lo: &i32, hi: &i32, ev: Box<dyn egui_event::Event>) -> Flow {
    let val = egui_event::try_extract!(ev.data(), i32)
        .copied()
        .unwrap_or(0);
    let clamped = val.clamp(*lo, *hi);
    Flow::Continue(Box::new(BasicEvent::new(ev.id(), clamped)))
}

// Named-field variant handler: same convention, field names are the param names.
fn scale_i32(factor: &i32, ev: Box<dyn egui_event::Event>) -> Flow {
    let val = egui_event::try_extract!(ev.data(), i32)
        .copied()
        .unwrap_or(0);
    Flow::Continue(Box::new(BasicEvent::new(ev.id(), val * factor)))
}

#[derive(Debug, DeriveProcess)]
enum ParamStages {
    /// Tuple variant: two fields forwarded as (&lo, &hi, source).
    #[process(clamp_i32)]
    Clamp(i32, i32),
    /// Named-field variant: field forwarded as (&factor, source).
    #[process(scale_i32)]
    Scale { factor: i32 },
}

#[test]
fn derive_process_tuple_variant_forwards_fields() {
    let stage = ParamStages::Clamp(0, 10);
    let result = stage.process(Box::new(BasicEvent::new(1, 15_i32)));
    match result {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(10));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
}

#[test]
fn derive_process_tuple_variant_below_lo() {
    let stage = ParamStages::Clamp(5, 20);
    let result = stage.process(Box::new(BasicEvent::new(1, 2_i32)));
    match result {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(5));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
}

#[test]
fn derive_process_named_field_variant_forwards_field() {
    let stage = ParamStages::Scale { factor: 3 };
    let result = stage.process(Box::new(BasicEvent::new(1, 7_i32)));
    match result {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(21));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
}

// ── #[derive(AppProcess)] 带字段变体 ──────────────────────────────────────────

// Tuple variant: (&delta, &mut Counter, ev)
fn counter_add(delta: &i32, app: &mut Counter, ev: Box<dyn egui_event::Event>) -> Flow {
    app.value += delta;
    Flow::Continue(ev)
}

// Named-field variant: (&target, &mut Counter, ev)
fn counter_set(target: &i32, app: &mut Counter, ev: Box<dyn egui_event::Event>) -> Flow {
    app.value = *target;
    Flow::Continue(ev)
}

#[derive(Debug, DeriveAppProcess)]
#[app_process(Counter)]
enum CounterParamStages {
    #[process(inc)]
    Inc, // unit: fn inc(&mut Counter, ev)
    #[process(counter_add)]
    Add(i32), // tuple: fn counter_add(&i32, &mut Counter, ev)
    #[process(counter_set)]
    Set { target: i32 }, // named: fn counter_set(&i32, &mut Counter, ev)
}

#[test]
fn derive_app_process_tuple_variant_forwards_fields() {
    let mut counter = Counter { value: 10 };
    CounterParamStages::Add(5).process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert_eq!(counter.value, 15);
}

#[test]
fn derive_app_process_named_field_variant_forwards_field() {
    let mut counter = Counter { value: 99 };
    CounterParamStages::Set { target: 42 }
        .process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert_eq!(counter.value, 42);
}

#[test]
fn derive_app_process_mixed_variants() {
    let mut counter = Counter::default();
    CounterParamStages::Inc.process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    CounterParamStages::Add(9).process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert_eq!(counter.value, 10);
    CounterParamStages::Set { target: 0 }
        .process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert_eq!(counter.value, 0);
}

// ── #[derive(Process)] 闭包语法 ────────────────────────────────────────────

#[derive(Debug, DeriveProcess)]
enum ClosureStages {
    /// Unit variant with closure: no fields, just ev.
    #[process(|ev| Flow::Continue(ev))]
    Pass,
    /// Tuple variant with closure: fields bound as _f0, _f1.
    #[process(|lo, hi, ev| {
        let val = egui_event::try_extract!(ev.data(), i32).copied().unwrap_or(0);
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), val.clamp(*lo, *hi))))
    })]
    Clamp(i32, i32),
    /// Named-field variant with closure.
    #[process(|factor, ev| {
        let val = egui_event::try_extract!(ev.data(), i32).copied().unwrap_or(0);
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), val * factor)))
    })]
    Scale { factor: i32 },
}

#[test]
fn derive_process_closure_unit_variant() {
    let result = ClosureStages::Pass.process(Box::new(BasicEvent::new(1, 7_i32)));
    match result {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(7));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
}

#[test]
fn derive_process_closure_tuple_variant() {
    let stage = ClosureStages::Clamp(0, 10);
    let result = stage.process(Box::new(BasicEvent::new(1, 15_i32)));
    match result {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(10));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
}

#[test]
fn derive_process_closure_named_variant() {
    let stage = ClosureStages::Scale { factor: 4 };
    let result = stage.process(Box::new(BasicEvent::new(1, 5_i32)));
    match result {
        Flow::Continue(ev) | Flow::Break(ev) => {
            assert_eq!(egui_event::try_extract!(ev.data(), i32).copied(), Some(20));
        }
        Flow::Drop => panic!("unexpected Drop"),
    }
}

// ── #[derive(AppProcess)] 闭包语法 ──────────────────────────────────────────

#[derive(Debug, DeriveAppProcess)]
#[app_process(Counter)]
enum ClosureAppStages {
    /// Unit with closure: (&mut Counter, ev).
    #[process(|app: &mut Counter, ev| { app.value += 1; Flow::Continue(ev) })]
    Inc,
    /// Tuple with closure: (&delta, &mut Counter, ev).
    #[process(|delta, app: &mut Counter, ev| { app.value += delta; Flow::Continue(ev) })]
    Add(i32),
    /// Named with closure: (&target, &mut Counter, ev).
    #[process(|target, app: &mut Counter, ev| { app.value = *target; Flow::Continue(ev) })]
    Set { target: i32 },
}

#[test]
fn derive_app_process_closure_unit_variant() {
    let mut counter = Counter::default();
    ClosureAppStages::Inc.process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert_eq!(counter.value, 1);
}

#[test]
fn derive_app_process_closure_tuple_variant() {
    let mut counter = Counter { value: 10 };
    ClosureAppStages::Add(5).process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert_eq!(counter.value, 15);
}

#[test]
fn derive_app_process_closure_named_variant() {
    let mut counter = Counter { value: 99 };
    ClosureAppStages::Set { target: 7 }.process(&mut counter, Box::new(BasicEvent::new(1, 0_i32)));
    assert_eq!(counter.value, 7);
}
