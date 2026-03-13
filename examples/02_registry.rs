// SPDX-License-Identifier: MIT OR Apache-2.0

// Example: using EventRegistry with derive macro

use {
    egui_event::{EventReader, EventRegistry},
    egui_event_macros::Event,
};

#[derive(Event, Debug, Clone)]
struct Login {
    username: String,
}

#[derive(Event, Debug, Clone)]
struct AuthResult {
    success: bool,
    message: String,
}

fn main() {
    let mut registry = EventRegistry::new();
    let mut login_reader = EventReader::<Login>::new();
    let mut auth_reader = EventReader::<AuthResult>::new();

    // Frame 1: UI sends a login event
    registry.send(Login {
        username: "alice".to_string(),
    });

    // Process login events and produce auth results
    let logins: Vec<_> = login_reader
        .read(registry.events::<Login>())
        .cloned()
        .collect();
    for login in logins {
        println!("Processing login for: {}", login.username);
        registry.send(AuthResult {
            success: true,
            message: format!("Welcome, {}!", login.username),
        });
    }

    // Read auth results
    for result in auth_reader.read(registry.events::<AuthResult>()) {
        println!("Auth: success={}, msg={}", result.success, result.message);
    }

    // End of frame
    registry.update();

    println!("Done!");
}
