// SPDX-License-Identifier: MIT OR Apache-2.0

// Example: using Dispatcher<S> for event → handler routing.
//
// Three handler forms: free fn, Type::method, closure.

use egui_event::{Dispatcher, Event, EventRegistry};

// Events
struct Login {
    username: String,
}
impl Event for Login {}

struct Logout;
impl Event for Logout {}

struct ChatMessage {
    text: String,
}
impl Event for ChatMessage {}

// Application state
#[derive(Default)]
struct App {
    current_user: Option<String>,
    chat_log: Vec<String>,
}

// Handler as Type::method — Rust desugars `&mut self` to first param
impl App {
    fn on_login(&mut self, event: &Login) {
        println!("[method] User logged in: {}", event.username);
        self.current_user = Some(event.username.clone());
    }

    fn on_logout(&mut self, _event: &Logout) {
        println!("[method] User logged out");
        self.current_user = None;
    }
}

// Handler as free fn
fn on_chat(app: &mut App, event: &ChatMessage) {
    println!("[fn] Chat: {}", event.text);
    app.chat_log.push(event.text.clone());
}

fn main() {
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    // Register handlers — all three forms
    let _ = dispatcher.on(&registry, App::on_login); // Type::method
    let _ = dispatcher.on(&registry, App::on_logout); // Type::method
    let _ = dispatcher.on(&registry, on_chat); // free fn
    let _ = dispatcher.on(&registry, |app: &mut App, event: &ChatMessage| {
        // closure
        if app.current_user.is_none() {
            println!("[closure] Dropped message (not logged in): {}", event.text);
        }
    });

    // --- Frame 1: login + chat ---
    println!("=== Frame 1 ===");
    registry.send(Login {
        username: "alice".to_string(),
    });
    registry.send(ChatMessage {
        text: "Hello everyone!".to_string(),
    });
    dispatcher.dispatch(&mut app, &registry);

    assert_eq!(app.current_user.as_deref(), Some("alice"));
    assert_eq!(app.chat_log.len(), 1);

    registry.update();

    // --- Frame 2: more chat ---
    println!("\n=== Frame 2 ===");
    registry.send(ChatMessage {
        text: "How's it going?".to_string(),
    });
    dispatcher.dispatch(&mut app, &registry);

    assert_eq!(app.chat_log.len(), 2);

    registry.update();

    // --- Frame 3: logout ---
    println!("\n=== Frame 3 ===");
    registry.send(Logout);
    dispatcher.dispatch(&mut app, &registry);

    assert!(app.current_user.is_none());
    println!("\nChat log: {:?}", app.chat_log);
}
