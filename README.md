# egui-event

Event-driven pipeline framework for [egui](https://github.com/emilk/egui) applications.

Decouple UI interactions from business logic using a
**Dispatcher → Pipeline → Process** architecture.  UI code only emits events;
all processing lives in composable pipeline stages.

## Crates

| Crate | Description |
|---|---|
| `egui-event` | Core runtime: `Dispatcher`, `Pipeline`, `DataType`, traits |
| `egui-event-macros` | `#[derive(Event)]` procedural macro |

## Core Concepts

```
UI (emit) ──► Dispatcher ──► Pipeline ──► [Stage₁] ──► [Stage₂] ──► Production
                                                             │
                                                         Flow::Drop  (discard)
                                                         Flow::Break (early exit)
                                                         Flow::Continue (pass on)
```

### `Event`

Any `Send + Sync + 'static` type that carries an `EventId` (`u64`) and a
`DataType` payload.

```rust
use egui_event::{Event, try_extract, basic_event::BasicEvent};

let ev = BasicEvent::new(1, 42_i32);
assert_eq!(ev.id(), 1);
assert_eq!(try_extract!(ev.data(), i32).copied(), Some(42));
```

Or derive it automatically:

```rust
use egui_event_macros::Event;

// ID auto-generated from FNV-1a hash of "LoginEvent"
#[derive(Clone, Event)]
pub struct LoginEvent {
    pub username: String,
}

// Each variant gets its own ID
#[derive(Clone, Event)]
pub enum UiAction {
    ButtonClicked(String),   // ID = hash("UiAction::ButtonClicked")
    SliderMoved(f32),        // ID = hash("UiAction::SliderMoved")
    #[event_id(999)]
    AdminReset,              // ID = 999 (explicit)
}
```

The macro generates **compile-time associated constants** so you never need a
separate `const` block:

```rust,ignore
// Struct: single constant
dispatcher.register(LoginEvent::EVENT_ID, pipeline);

// Enum: one constant per variant (CamelCase → SCREAMING_SNAKE_CASE + _ID)
dispatcher.register(UiAction::BUTTON_CLICKED_ID, p1);
dispatcher.register(UiAction::SLIDER_MOVED_ID,   p2);
dispatcher.register(UiAction::ADMIN_RESET_ID,    p3);

// Match productions without magic numbers:
for ev in dispatcher.take_productions() {
    match ev.id() {
        LoginEvent::EVENT_ID          => { /* ... */ }
        UiAction::BUTTON_CLICKED_ID   => { /* ... */ }
        UiAction::SLIDER_MOVED_ID     => { /* ... */ }
        _ => {}
    }
}
```

### `DataType`

Typed payload enum.  Supports primitive scalars, composite values, and
arbitrary user types via `Custom(Arc<dyn Any + Send + Sync>)`.

```rust
use egui_event::{DataType, try_extract};

// Primitives
let _ = DataType::from(42_i32);
let _ = DataType::from("hello");

// Tuple → Complex — access elements via as_pair / as_triple
let pair: DataType = (1_i32, 2_i64).into();
let (a, b) = pair.as_pair::<i32, i64>().unwrap();
assert_eq!(*a, 1);

// Arbitrary struct
#[derive(Clone)]
struct Config { debug: bool }
let d = DataType::custom(Config { debug: true });
let cfg = d.as_any().downcast_ref::<Config>().unwrap();
assert!(cfg.debug);
```

### `Pipeline` + `Process`

A pipeline is a sequence of `Box<dyn Process>` stages.  Each stage returns a
`Flow` controlling the pipeline:

| `Flow` variant | Effect |
|---|---|
| `Continue(event)` | Pass (possibly transformed) event to the next stage |
| `Break(event)` | Stop the pipeline; emit `event` as a production |
| `Drop` | Discard the event; no production |

```rust
use egui_event::{basic_event::BasicEvent, fn_process::FnProcess, try_extract, Flow, Pipeline};

let mut pipeline = Pipeline::new();

// Stage: add 10 to the i32 payload
pipeline.add_stage(Box::new(FnProcess::new(|ev| {
    let val = try_extract!(ev.data(), i32).copied().unwrap_or(0);
    Flow::Continue(Box::new(BasicEvent::new(ev.id(), val + 10)))
})));

let result = pipeline.run(Box::new(BasicEvent::new(1, 5_i32)));
match result {
    Flow::Continue(ev) | Flow::Break(ev) => {
        assert_eq!(try_extract!(ev.data(), i32).copied(), Some(15));
    }
    Flow::Drop => {}
}

Use `FnProcess::new(closure)` for ad-hoc stages.  For reusable logic implement
`Process` on a named struct:

```rust
use egui_event::{Event, try_extract, Flow, Process};

#[derive(Debug)]
struct ValidatePositive;

impl Process for ValidatePositive {
    fn process(&self, source: Box<dyn Event>) -> Flow {
        if try_extract!(source.data(), i32).copied().unwrap_or(0) >= 0 {
            Flow::Continue(source)
        } else {
            Flow::Drop
        }
    }
}
```

### `Dispatcher`

The central hub.  Register pipelines by event ID, emit events, and consume
productions each frame.

```rust
use egui_event::{basic_event::BasicEvent, fn_process::FnProcess, try_extract, Dispatcher, Flow, Pipeline};

let mut dispatcher = Dispatcher::new();

// Build and register a pipeline
let mut p = Pipeline::new();
p.add_stage(Box::new(FnProcess::new(|ev| {
    let n = try_extract!(ev.data(), i32).copied().unwrap_or(0);
    Flow::Continue(Box::new(BasicEvent::new(2, n * 2)))
})));
dispatcher.register(1, p);

// Synchronous dispatch (on the calling thread)
dispatcher.emit(Box::new(BasicEvent::new(1, 21_i32)));
dispatcher.run();

let prods = dispatcher.take_productions();
assert_eq!(try_extract!(prods[0].data(), i32).copied(), Some(42));
```

#### egui frame loop integration

```rust
// In eframe::App::update(...)

// 1. Process synchronous queue
self.dispatcher.run();

// 2. Collect async results (non-blocking)
self.dispatcher.poll_productions();

// 3. Apply state updates from productions
for ev in self.dispatcher.take_productions() {
    if ev.id() == MY_EVENT_ID {
        // update self.state …
    }
}

// 4. Build UI — emit new events
if ui.button("Go").clicked() {
    self.dispatcher.emit(Box::new(BasicEvent::new(MY_EVENT_ID, 0_i32)));
}
```

#### Async dispatch (non-blocking pipelines)

For heavy work that must not block the egui frame:

```rust
// Runs in a background thread; result arrives via channel
dispatcher.emit_async(Box::new(BasicEvent::new(HEAVY_TASK, ())));

// Poll each frame — zero cost when nothing has arrived
dispatcher.poll_productions();
```

#### Inline dispatch (bypass the queue)

Use `dispatch` to run a pipeline immediately on the calling thread, without
going through the pending queue.  The production is available before the method
returns:

```rust
// Runs the pipeline inline; production is available immediately
dispatcher.dispatch(Box::new(BasicEvent::new(1, 7_i32)));
let prods = dispatcher.take_productions();
assert_eq!(try_extract!(prods[0].data(), i32).copied(), Some(14));
```

#### Constructors and initial queue capacity

| Constructor | Pool size | Initial pending queue capacity |
|-------------|-----------|-------------------------------|
| `Dispatcher::new()` | `available_parallelism` | 1024 |
| `Dispatcher::with_pool_size(n)` | `n` | 1024 |
| `Dispatcher::with_config(pool, cap)` | `pool` | `cap` |

The pending queue grows automatically — `emit` never blocks.  The capacity
parameter is only an initial allocation hint for `VecDeque::with_capacity`.

### `try_extract!` macro

Convenience helper for downcasting a `DataType` payload.  Returns `Option<&T>`.
Use `str` as the type to extract string payloads as `Option<&str>` directly:

```rust
use egui_event::{try_extract, Event, basic_event::BasicEvent};

let ev = BasicEvent::new(1, 42_i32);
let data = ev.data();         // bind before calling macro
if let Some(n) = try_extract!(data, i32) {
    println!("got i32: {}", n);
}

// String payload — use `str` for &str directly
let ev = BasicEvent::new(2, "hello");
let data = ev.data();
assert_eq!(try_extract!(data, str), Some("hello"));
```

### `AppProcess<App>` — main-thread app-aware stages

Use `AppProcess<App>` when a pipeline stage needs **mutable access to your `App`**
state.  Unlike `Process`, it does **not** require `Send + Sync` and runs exclusively
on the egui main thread.

| Trait | Use when |
|---|---|
| `Process` | Pure data transformation; no app state needed |
| `AppProcess<App>` | Stage needs to call app methods / mutate app state |

```rust
use egui_event::{AppPipeline, app_process::FnAppProcess, basic_event::BasicEvent, Flow};

#[derive(Debug, Default)]
struct MyApp { counter: i32 }

let mut pipeline: AppPipeline<MyApp> = AppPipeline::new();

// Closure stage
pipeline.add_stage(Box::new(FnAppProcess::new(|app: &mut MyApp, ev| {
    app.counter += 1;
    Flow::Continue(ev)
})));

// Named struct stage
use egui_event::app_process::AppProcess;

#[derive(Debug)]
struct ResetStage;

impl AppProcess<MyApp> for ResetStage {
    fn process(&self, app: &mut MyApp, ev: Box<dyn egui_event::Event>) -> Flow {
        app.counter = 0;
        Flow::Continue(ev)
    }
}

let mut app = MyApp::default();
pipeline.run(&mut app, Box::new(BasicEvent::new(1, 0_i32)));
assert_eq!(app.counter, 1);
```

`AppPipeline<App>` itself implements `AppProcess<App>`, so pipelines can be nested.
See `examples/11_app_process.rs` for a full shopping-cart demonstration.

### `AppDispatcher<App>` — synchronous main-thread dispatcher

`AppDispatcher<App>` combines pure [`Pipeline`] and [`AppPipeline`] routing
under one synchronous dispatcher — no thread pool, no async channel.
Each event ID maps to **exactly one** slot (pure or app, never both).

| Method | Registers |
|---|---|
| `register(id, Pipeline)` | Pure pipeline — data transformation, no app access |
| `register_app(id, AppPipeline)` | App pipeline — receives `&mut App` |

```rust
// In eframe::App::update()
self.app_dispatcher.run(&mut *self); // processes all pending events
for ev in self.app_dispatcher.take_productions() {
    // handle productions from pure pipelines
}
```

See `examples/12_app_dispatcher.rs` for a full task-manager demonstration.

## Feature Flags

| Feature | Default | Description |
|---|---|---|
| `macros` | off | Re-exports `egui-event-macros` |

Add to `Cargo.toml`:

```toml
egui-event = { version = "0.1", features = ["macros"] }
# or reference separately:
egui-event-macros = { version = "0.1" }
```

## Testing

```
cargo test
```

42 integration tests + 39 macro_derive tests + 22 doctests cover:

- All `DataType` variants and `Complex`/`Custom` access
- `Pipeline` flow control (`Continue`, `Break`, `Drop`, multi-stage ordering)
- `Dispatcher` sync/async dispatch, multiple productions, pipeline unregistration
- `AppProcess<App>` trait, `AppPipeline` nesting, and `FnAppProcess` closure adapter
- `AppDispatcher<App>` mixed pure/app pipeline routing

## Design trade-offs

| Choice | Rationale |
|---|---|
| `Box<dyn Process>` (no generics) | Heterogeneous stage lists; no monomorphisation explosion |
| `DataType::Complex(Vec<DataType>)` instead of `Vec<Box<dyn Transform>>` | Free `Clone + Debug + Send + Sync`; no `dyn-clone` dependency |
| `DataType::Custom(Arc<dyn Any>)` | Arbitrary payloads without modifying the library; `Arc` = cheap clone + thread-safe |
| `thread::spawn` for async | Replaced by fixed-size thread pool; no async runtime dependency |
| FNV-1a compile-time ID hashing | Zero runtime cost; stable across runs; collision probability negligible for typical event counts |
