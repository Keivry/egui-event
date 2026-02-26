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

// ── Associated constants (EVENT_ID / variant *_ID) ───────────────────────────────────────────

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
fn derive_enum_event_id_is_first_variant() {
    // EVENT_ID is the ID of the first variant (ButtonClicked).
    assert_eq!(UiAction::EVENT_ID, UiAction::BUTTON_CLICKED_ID);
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
    let matched = match id {
        LoginEvent::EVENT_ID => true,
        _ => false,
    };
    assert!(matched);
}
