// SPDX-License-Identifier: MIT OR Apache-2.0

// Example: basic usage of Events<T> and EventReader<T>

use egui_event::{Event, EventReader, Events};

// Define an event type.
struct Message {
    text: String,
}

impl Event for Message {}

fn main() {
    let mut events = Events::<Message>::new();
    let mut reader = EventReader::<Message>::new();

    // Frame 1: send some events
    events.send(Message {
        text: "hello".to_string(),
    });
    events.send(Message {
        text: "world".to_string(),
    });

    // Read events
    for msg in reader.read(&events) {
        println!("Got: {}", msg.text);
    }

    // End of frame: swap buffers
    events.update();

    // Frame 2: events from frame 1 are still visible (double-buffered)
    // But our reader already consumed them, so nothing new here.
    {
        let cursor = reader.read(&events);
        println!("Unread events in frame 2: {}", cursor.len());
    } // block required to release the mutable borrow on `reader` before the next `reader.read(...)`
    // call

    // Send a new event
    events.send(Message {
        text: "frame 2 event".to_string(),
    });

    // Read new events
    for msg in reader.read(&events) {
        println!("Got: {}", msg.text);
    }

    events.update();

    // Frame 3: events from frame 1 are now gone (cleared after 2 updates)
    println!("Total buffered events: {}", events.len());
}
