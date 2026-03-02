# egui-event

Type-safe event system for [egui](https://github.com/emilk/egui) applications, inspired by [bevy](https://bevyengine.org/)'s `Events<T>` / `EventReader<T>`.

Decouple UI interactions from business logic with compile-time type safety — no runtime downcasting, no `dyn Event`, no `Box<dyn Any>`.

## Crates

| Crate | Description |
|---|---|
| `egui-event` | Core: `Events<T>`, `EventReader<T>`, `EventRegistry`, `Dispatcher<S>`, `Signal<E>`, `Signals<S>` |
| `egui-event-macros` | `#[derive(Event)]` and `#[derive(EventSet)]` procedural macros |

## Core Concepts

```
UI (send) ──► EventRegistry ──► Events<Login> ──► EventReader<Login> ──► handler (manual poll)
                             ├── Events<Auth>  ──► EventReader<Auth>  ──► handler (manual poll)
                             └── Events<Ui>    ──► Dispatcher<App>   ──► App::on_ui (auto-route)

Signal<E> ──► emit(event) ──► observer A (immediate)
                          ├── observer B (immediate)
                          └── observer C (immediate)

Signals<S> ──► emit<Login>(state, ev) ──► observer A(state, ev)
                  └── emit<Logout>(state, ev) ──► observer B(state, ev)
```

### `Event` trait

Any `Send + Sync + 'static` type can be an event:

```rust
use egui_event::Event;

struct Login {
    username: String,
}

impl Event for Login {}
```

Or derive it:

```rust
use egui_event_macros::Event;

#[derive(Event)]
struct Login {
    username: String,
}

#[derive(Event)]
enum UiAction {
    ButtonClicked(String),
    SliderMoved(f32),
}
```

Or use `#[derive(EventSet)]` to expand each enum variant into its own dedicated
event struct. This is useful when you have many logically-related events and
want to avoid writing a separate struct for each one:

```rust
use egui_event_macros::EventSet;

#[derive(EventSet)]
pub enum AppAction {
    Login { username: String },
    Logout,
    ButtonClicked(String),
}

// Generates:
//   pub struct Login { pub username: String }
//   pub struct Logout;
//   pub struct ButtonClicked(pub String);
//   impl Event for Login {}
//   impl Event for Logout {}
//   impl Event for ButtonClicked {}
//   impl Event for AppAction {}          // enum itself stays an Event too
//   impl From<Login>        for AppAction { ... }
//   impl From<Logout>       for AppAction { ... }
//   impl From<ButtonClicked> for AppAction { ... }

// Use each variant as an independent event type:
// registry.send(Login { username: "alice".to_string() });
// registry.send(Logout);
//
// Or convert to the enum and send that:
// registry.send(Login { username: "alice".to_string() }.into()); // → AppAction::Login
```

### `Events<E>` — double-buffered storage

Events persist for **2 update cycles** (double-buffered), so readers that run every frame never miss events.

```rust
use egui_event::{Event, Events};

struct Ping;
impl Event for Ping {}

let mut events = Events::<Ping>::new();

// Frame 1: send events
events.send(Ping);
events.send(Ping);
assert_eq!(events.len(), 2);

// End of frame
events.update();

// Frame 2: events still visible (in old buffer)
assert_eq!(events.len(), 2);

// End of frame
events.update();

// Frame 3: events cleared (expired after 2 cycles)
assert_eq!(events.len(), 0);
```

### `EventReader<E>` — cursor-based reading

Each reader independently tracks its position. Multiple readers per event type work correctly.

The cursor advances **lazily** — events you don't iterate remain unread and will be returned on the next `read()` call.

```rust
use egui_event::{Event, EventReader, Events};

struct Count(i32);
impl Event for Count {}

let mut events = Events::<Count>::new();
let mut reader = EventReader::<Count>::new();

events.send(Count(1));
events.send(Count(2));

// Read all unread events
for ev in reader.read(&events) {
    println!("count: {}", ev.0);
}

// Send more
events.send(Count(3));

// Reader only sees the new event
let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
assert_eq!(values, vec![3]);
```

### `EventRegistry` — centralized event management

Manages all event types in one place. Auto-registers event types on first `send()`.

```rust
use egui_event::{Event, EventReader, EventRegistry};

#[derive(Clone, Debug)]
struct Login { username: String }
impl Event for Login {}

#[derive(Clone, Debug)]
struct AuthResult { success: bool }
impl Event for AuthResult {}

let mut registry = EventRegistry::new();
let mut login_reader = EventReader::<Login>::new();
let mut auth_reader = EventReader::<AuthResult>::new();

// Send a login event
registry.send(Login { username: "alice".to_string() });

// Process: read logins, produce auth results
let logins: Vec<_> = login_reader
    .read(registry.events::<Login>())
    .cloned()
    .collect();
for login in logins {
    registry.send(AuthResult { success: true });
}

// Read auth results
for result in auth_reader.read(registry.events::<AuthResult>()) {
    println!("auth: {}", result.success);
}

// End of frame — swap all buffers
registry.update();
```

### egui frame loop integration

```rust,ignore
// In eframe::App::update(...)

// 1. Swap buffers at frame start
self.registry.update();

// 2. Process events from previous frame
let clicks: Vec<_> = self.click_reader
    .read(self.registry.events::<ButtonClick>())
    .cloned()
    .collect();
for click in clicks {
    self.handle_click(click);
}

// 3. Build UI — send new events
if ui.button("Go").clicked() {
    self.registry.send(ButtonClick { id: "go".to_string() });
}
```

### Borrow checker pattern

Reading events (`&Events<E>`) and writing to `EventRegistry` (`&mut self`) can't happen simultaneously. Collect events first, then send new ones:

```rust,ignore
// Collect first (immutable borrow)
let logins: Vec<_> = reader.read(registry.events::<Login>()).cloned().collect();
// Then send (mutable borrow)
for login in logins {
    registry.send(AuthResult { success: true });
}
```

### `Dispatcher<S>` — event → handler routing

Automatically dispatches events to registered handlers. Accepts free functions, `Type::method`, and closures — all unified under `FnMut(&mut S, &E)`. Handlers are called in **registration order** (deterministic).

```rust
use egui_event::{Dispatcher, Event, EventRegistry};

struct Login { username: String }
impl Event for Login {}

struct Logout;
impl Event for Logout {}

#[derive(Default)]
struct App { user: Option<String> }

// Type::method — Rust desugars &mut self to first param
impl App {
    fn on_login(&mut self, event: &Login) {
        self.user = Some(event.username.clone());
    }
}

// Free function
fn on_logout(app: &mut App, _event: &Logout) {
    app.user = None;
}

let mut registry = EventRegistry::new();
let mut dispatcher = Dispatcher::<App>::new();
let mut app = App::default();

// `on()` returns HandlerId — capture it if you need to remove the handler later;
// use `let _ = dispatcher.on(...)` to explicitly discard it when removal isn't needed.
let login_id = dispatcher.on(&registry, App::on_login);    // Type::method
let _         = dispatcher.on(&registry, on_logout);         // free fn
let _         = dispatcher.on(&registry, |app: &mut App, e: &Login| {  // closure
    println!("Logged in: {}", e.username);
});

registry.send(Login { username: "alice".to_string() });
dispatcher.dispatch(&mut app, &registry);
assert_eq!(app.user.as_deref(), Some("alice"));

registry.update();

registry.send(Logout);
dispatcher.dispatch(&mut app, &registry);
assert!(app.user.is_none());
```

Each handler owns an independent `EventReader`, so multiple handlers for the same event type each track their own read position. Handlers only see events they haven't processed yet.

### `Signal<E>` — immediate observer dispatch

`Signal<E>` is inspired by Bevy's Observer pattern. Unlike `Events<E>`, there is no buffering, no frame lifecycle, and no cursor. Observers are called **synchronously at the point of `emit()`** in registration order.

Use `Signal<E>` for reactive callbacks that must fire immediately (e.g., state-change notifications, reactive UI updates outside the frame loop).

```rust
use egui_event::{Event, Signal};

struct Clicked(String);
impl Event for Clicked {}

let mut sig: Signal<Clicked> = Signal::new();

// Register observers — returns ObserverId for later removal
let id = sig.observe(|e: &Clicked| println!("clicked: {}", e.0));
sig.observe(|e: &Clicked| println!("also clicked: {}", e.0));

sig.emit(&Clicked("button".to_string()));
// prints: "clicked: button"
// prints: "also clicked: button"

// Remove a specific observer
sig.remove(id);
sig.emit(&Clicked("button".to_string()));
// prints only: "also clicked: button"
```

| | `Events<E>` + `EventReader<E>` | `Signal<E>` |
|---|---|---|
| Dispatch | Deferred (next poll) | Immediate (at `emit`) |
| Storage | Double-buffered | None |
| Reader pattern | Cursor (pull) | Observer (push) |
| Multiple consumers | Independent cursors | All observers called |
| Observer removal | N/A | Per-observer via `ObserverId` |
| Use case | Frame-based game/UI loops | Reactive callbacks |

### `Signals<S>` — multi-type immediate observer hub

`Signals<S>` manages observers for **multiple event types** in one registry, each observer
receiving shared mutable state `S`. Observers fire **synchronously at the point of `emit()`**
in registration order — no buffering, no frame lifecycle.

Use it when you want `Signal<E>`-style immediacy across many event types without a separate
`Signal<E>` field for each one.

```rust
use egui_event::{Event, Signals};

struct Login { username: String }
impl Event for Login {}

struct Logout;
impl Event for Logout {}

#[derive(Default)]
struct App { user: Option<String> }

let mut registry = Signals::<App>::new();
let mut app = App::default();

let _ = registry.observe(|app: &mut App, e: &Login| {
    app.user = Some(e.username.clone());
});
let logout_id = registry.observe(|app: &mut App, _e: &Logout| {
    app.user = None;
});

registry.emit(&mut app, &Login { username: "alice".to_string() });
assert_eq!(app.user.as_deref(), Some("alice"));

registry.emit(&mut app, &Logout);
assert!(app.user.is_none());

// Remove a specific observer by id
registry.remove(logout_id);
```

| | `Signal<E>` | `Dispatcher<S>` | `Signals<S>` |
|---|---|---|---|
| Observer signature | `FnMut(&E)` | `FnMut(&mut S, &E)` | `FnMut(&mut S, &E)` |
| Dispatch | Immediate | Deferred (buffered) | Immediate |
| Multiple event types | One per instance | One instance | One instance |
| State access | ✗ | ✓ | ✓ |
| Observer removal | Per-observer `ObserverId` | Per-handler `HandlerId` | Per-observer `ObserverId` |

## Feature Flags

| Feature | Default | Description |
|---|---|---|
| `macros` | off | Re-exports `egui-event-macros` (`#[derive(Event)]`, `#[derive(EventSet)]`) |

```toml
[dependencies]
egui-event = { version = "0.4", features = ["macros"] }
```

## Testing

```
cargo test
```

Integration tests + unit tests cover:

- `Events<E>` double-buffering, send, update, clear, persistence across cycles
- `EventReader<E>` cursor tracking, lazy advancement, partial consumption, multiple independent readers, cross-frame reads
- `EventCursor` exact-size iteration
- `EventRegistry` auto-registration, typed access, update cycles, clear
- `#[derive(Event)]` for structs, enums, and generics
- `#[derive(EventSet)]` per-variant struct generation, `From` conversions, and `Event` impls
- `Dispatcher<S>` fn/method/closure handlers, multi-handler, cursor tracking, frame survival
- `Signal<E>` observer registration, immediate dispatch, observer removal, ordering
- `Signals<S>` multi-type immediate dispatch, state access, observer lifecycle

## Design trade-offs

| Choice | Rationale |
|---|---|
| `Events<E>` generic (no `dyn`) | Compile-time type safety; zero-cost reads; no downcasting |
| Double-buffering (2 cycles) | Events survive across frame boundaries; readers never miss |
| Lazy cursor advancement | Partial iteration leaves unconsumed events available on next `read()` |
| `EventRegistry` with `TypeId` key | Single-owner registry; type-erased storage with type-safe accessors |
| No `rayon` / thread pool | Synchronous by design; async concerns belong in the application layer |
| Marker trait `Event` (no methods) | Maximum flexibility; any `Send + Sync + 'static` type qualifies |
| `EventReader` cursor (not subscription) | Multiple readers per event type; no callback registration overhead |
| `Dispatcher<S>` with `FnMut(&mut S, &E)` | Handler routing separated from storage; `&mut S` + `&EventRegistry` avoids borrow conflict |
| `Dispatcher<S>` uses `Vec` for handler storage | Deterministic cross-type dispatch order; handlers for all event types called in registration order |
| `Signal<E>` / `Signals<S>` immediate dispatch | Complements buffered `Events<E>` for reactive/callback patterns; `Signals<S>` adds multi-type + state access |

## Migration from v0.2

The v0.3 release is a complete rewrite. The old `Dispatcher → Pipeline → Process` architecture has been replaced.

## Migration from v0.3 to v0.5

Cross-type dispatch order is now **strictly deterministic** — `Dispatcher` stores all handlers in a
flat `Vec` in registration order. Handlers for different event types fire in the exact sequence
their `on()` calls were made, regardless of event type.
If your code previously worked around non-deterministic ordering, that workaround can now be removed.

`Dispatcher::on()` now takes `&EventRegistry` as its first argument and returns a `HandlerId`
(`#[must_use]`). Update call sites:

```rust,ignore
// before (v0.4)
dispatcher.on(App::on_login);

// after (v0.5 — pass &registry, discard HandlerId explicitly)
let _ = dispatcher.on(&registry, App::on_login);

// or capture when you need to remove the handler later
let id = dispatcher.on(&registry, App::on_login);
```

| v0.2 | v0.3 |
|---|---|
| `Payload` enum | Your own types (direct) |
| `Box<dyn Event>` | `Events<MyEvent>` |
| `Pipeline` + `Process` | `Dispatcher<S>` + `EventReader<T>::read()` |
| `Dispatcher` | `EventRegistry` |
| `try_extract!` macro | Pattern matching on your types |
| `Flow::Continue/Break/Drop` | Application logic |
| `BasicEvent::new(id, data)` | `registry.send(MyEvent { ... })` |
| `AppProcess<App>` | Direct `&mut App` access in handler |
| `EventId` (u64) | `TypeId` (automatic) |
