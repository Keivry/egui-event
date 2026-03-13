// SPDX-License-Identifier: MIT OR Apache-2.0

use egui_event_macros::EventSet;

#[derive(EventSet)]
struct NotAnEnum {
    field: i32,
}

fn main() {}
