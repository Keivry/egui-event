use egui_event_macros::EventSet;

#[derive(EventSet)]
struct NotAnEnum {
    field: i32,
}

fn main() {}
