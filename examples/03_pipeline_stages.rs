//! # Multi-stage pipeline: parse → validate → normalise
//!
//! Demonstrates a real-world **validation pipeline** built from named `Process`
//! structs instead of ad-hoc closures.  Each stage has a single responsibility:
//!
//! | Stage              | Responsibility                              |
//! |--------------------|---------------------------------------------|
//! | `ParseTemperature` | Extract `f64` from the payload; drop on err |
//! | `ValidateRange`    | Drop if outside `[-100.0, 100.0]`           |
//! | `NormaliseScale`   | Convert Celsius → Kelvin                    |
//!
//! `Flow::Drop` short-circuits the pipeline so invalid data never reaches
//! downstream consumers.
//!
//! Run with:
//! ```text
//! cargo run --example 03_pipeline_stages
//! ```

use egui_event::{
    Dispatcher,
    Event,
    Flow,
    Pipeline,
    Process,
    basic_event::BasicEvent,
    try_extract,
};

const TEMPERATURE_EVENT: u64 = 10;

// ── Stage 1: parse ───────────────────────────────────────────────────────────

/// Accepts any numeric payload and normalises it to `f64`.
/// Drops the event if the payload is not a recognised numeric type.
#[derive(Debug)]
struct ParseTemperature;

impl Process for ParseTemperature {
    fn process(&self, source: Box<dyn Event>) -> Flow {
        let data = source.data();
        // Accept both f32 and f64 inputs.
        let celsius: Option<f64> = try_extract!(data, f64)
            .copied()
            .or_else(|| try_extract!(data, f32).map(|v| f64::from(*v)));

        match celsius {
            Some(c) => {
                // Re-wrap as f64 so later stages always see a uniform type.
                Flow::Continue(Box::new(BasicEvent::new(source.id(), c)))
            }
            None => {
                eprintln!("[ParseTemperature] non-numeric payload — dropping");
                Flow::Drop
            }
        }
    }
}

// ── Stage 2: validate ────────────────────────────────────────────────────────

/// Drops events whose value falls outside the physically plausible range.
#[derive(Debug)]
struct ValidateRange {
    min: f64,
    max: f64,
}

impl Process for ValidateRange {
    fn process(&self, source: Box<dyn Event>) -> Flow {
        let celsius = try_extract!(source.data(), f64)
            .copied()
            .unwrap_or(f64::NAN);
        if celsius >= self.min && celsius <= self.max {
            Flow::Continue(source)
        } else {
            eprintln!(
                "[ValidateRange] {celsius}°C out of [{}, {}] — dropping",
                self.min, self.max
            );
            Flow::Drop
        }
    }
}

// ── Stage 3: normalise ───────────────────────────────────────────────────────

/// Converts Celsius to Kelvin so all downstream consumers work in a single unit.
#[derive(Debug)]
struct NormaliseScale;

impl Process for NormaliseScale {
    fn process(&self, source: Box<dyn Event>) -> Flow {
        let celsius = try_extract!(source.data(), f64).copied().unwrap_or(0.0);
        let kelvin = celsius + 273.15;
        Flow::Continue(Box::new(BasicEvent::new(source.id(), kelvin)))
    }
}

// ── Main ─────────────────────────────────────────────────────────────────────

fn main() {
    let mut dispatcher = Dispatcher::new();

    let mut pipeline = Pipeline::new();
    pipeline.add_stage(Box::new(ParseTemperature));
    pipeline.add_stage(Box::new(ValidateRange {
        min: -100.0,
        max: 100.0,
    }));
    pipeline.add_stage(Box::new(NormaliseScale));
    dispatcher.register(TEMPERATURE_EVENT, pipeline);

    // ── Test cases ───────────────────────────────────────────────────────────

    struct Case {
        label: &'static str,
        payload: egui_event::DataType,
        expect_kelvin: Option<f64>,
    }

    let cases = vec![
        Case {
            label: "valid 20 °C f64",
            payload: 20.0_f64.into(),
            expect_kelvin: Some(293.15),
        },
        Case {
            label: "valid 0 °C as f32",
            payload: 0.0_f32.into(),
            expect_kelvin: Some(273.15),
        },
        Case {
            label: "out-of-range 200 °C",
            payload: 200.0_f64.into(),
            expect_kelvin: None,
        },
        Case {
            label: "bad payload (string)",
            payload: "hot".into(),
            expect_kelvin: None,
        },
        Case {
            label: "edge: exactly -100 °C",
            payload: (-100.0_f64).into(),
            expect_kelvin: Some(173.15),
        },
    ];

    let mut passed = 0_usize;
    let total = cases.len();

    for case in cases {
        dispatcher.emit(Box::new(BasicEvent::new(TEMPERATURE_EVENT, case.payload)));
        dispatcher.run();
        let prods = dispatcher.take_productions();

        match case.expect_kelvin {
            Some(expected_k) => {
                assert_eq!(
                    prods.len(),
                    1,
                    "[{}] expected 1 production, got {}",
                    case.label,
                    prods.len()
                );
                let kelvin = try_extract!(prods[0].data(), f64)
                    .copied()
                    .expect("f64 payload");
                assert!(
                    (kelvin - expected_k).abs() < 1e-9,
                    "[{}] expected {expected_k} K, got {kelvin} K",
                    case.label
                );
                println!("[{}] → {kelvin:.2} K ✓", case.label);
            }
            None => {
                assert!(
                    prods.is_empty(),
                    "[{}] expected 0 productions, got {}",
                    case.label,
                    prods.len()
                );
                println!("[{}] → dropped (expected) ✓", case.label);
            }
        }

        passed += 1;
    }

    println!("03_pipeline_stages: {passed}/{total} cases passed ✓");
}
