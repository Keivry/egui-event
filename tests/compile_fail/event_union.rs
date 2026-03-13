// SPDX-License-Identifier: MIT OR Apache-2.0

use egui_event_macros::Event;

#[derive(Event)]
union MyUnion {
    x: i32,
    y: f32,
}

fn main() {}
