// SPDX-License-Identifier: MIT OR Apache-2.0

use egui_event_macros::Event;

#[derive(Event)]
struct Lifetime<'a>(&'a str);

fn main() {}
