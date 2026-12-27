//! Questions to begin with, by topic, after those of WinMon.

use eframe::egui::{Button, Ui};

use crate::{
    lang::{mark, tr},
    widgets::chosen,
};

/// What a menu says and what it asks.
type Suggestion = (&'static str, &'static str);

const TOPICS: [(&str, &[Suggestion]); 4] = [
    (
        mark("Live performance"),
        &[
            (
                mark("Top CPU processes"),
                mark("Which processes are using the most CPU right now?"),
            ),
            (
                mark("Top memory processes"),
                mark("Which processes are using the most memory right now?"),
            ),
            (
                mark("Top GPU processes"),
                mark("Which processes are using the most GPU right now?"),
            ),
            (mark("Diagnose a slowdown"), mark("Why is my PC slow?")),
            (
                mark("Check memory pressure"),
                mark("Show live memory pressure."),
            ),
            (mark("Check GPU memory"), mark("How much VRAM am I using?")),
            (
                mark("Check GPU temperature"),
                mark("Is my GPU overheating?"),
            ),
            (
                mark("Check free disk space"),
                mark("Are any of my disks getting full?"),
            ),
            (
                mark("Disk latency and CPU temperature"),
                mark("Show current disk latency and CPU temperature."),
            ),
            (
                mark("Current readings and hardware specs"),
                mark("Show current readings alongside hardware specs."),
            ),
        ],
    ),
    (
        mark("Apps, services, and network"),
        &[
            (
                mark("Top apps in the last 24 hours"),
                mark("What apps used the most CPU in the last 24 hours?"),
            ),
            if cfg!(target_os = "macos") {
                (
                    mark("Jobs by memory"),
                    mark("Which jobs of launchd are using the most memory right now?"),
                )
            } else {
                (
                    mark("Service hosts by memory"),
                    mark("Which services are using the most private memory right now?"),
                )
            },
            (
                mark("Inspect startup apps"),
                mark("Which apps launch automatically when I sign in?"),
            ),
            (
                mark("Apps using the network now"),
                mark("Which apps are using the network right now?"),
            ),
            (
                mark("Top uploads and downloads, last 15 minutes"),
                mark("Which apps sent and received the most data in the last 15 minutes?"),
            ),
            (
                mark("Connection reliability, last 30 minutes"),
                mark("Show network reliability over the last 30 minutes."),
            ),
            (
                mark("Top apps by read/write I/O this week"),
                mark("Which apps used the most disk I/O this week?"),
            ),
        ],
    ),
    (
        mark("Recorded history and crashes"),
        &[
            (
                mark("Peak CPU and disk latency, last 30 minutes"),
                mark("What were the peak CPU usage and disk latency in the last 30 minutes?"),
            ),
            (
                mark("Performance over the last 24 hours"),
                mark("How has my computer been performing over the last 24 hours?"),
            ),
            (
                mark("Choppy video call, last 10 minutes"),
                mark("Why did my video call stutter in the last 10 minutes?"),
            ),
            (
                mark("System log events"),
                mark("Show Windows System log events from the last 24 hours"),
            ),
            (
                mark("Last capture trigger"),
                mark("What triggered the last capture?"),
            ),
            (
                mark("Compare saved incidents"),
                mark("Compare the last two saved incidents"),
            ),
        ],
    ),
    (
        mark("Capture rules and follow-ups"),
        &[
            (
                mark("Your capture rules"),
                mark("What capture rules do I have?"),
            ),
            (
                mark("Draft a CPU capture rule"),
                mark("Draft an automatic capture rule for System CPU above 90% for 30 seconds."),
            ),
            (
                mark("Draft a CPU temperature capture rule"),
                mark(
                    "Draft an automatic capture rule for CPU temperature above 90 degrees Celsius for 30 seconds.",
                ),
            ),
            (
                mark("Draft a memory pressure rule"),
                mark(
                    "Draft an automatic capture rule for memory pressure above 90% for 30 seconds.",
                ),
            ),
        ],
    ),
];

/// The topics, each with a menu of its own. Returns what to ask.
pub fn menu(ui: &mut Ui) -> Option<&'static str> {
    let mut asked = None;
    for (topic, suggestions) in TOPICS {
        ui.menu_button(tr(topic), |ui| {
            for (name, question) in suggestions {
                if chosen(ui, Button::new(tr(name))) {
                    asked = Some(tr(question));
                }
            }
        });
    }
    asked
}

/// Whether a text is one of these questions.
pub fn has(text: &str) -> bool {
    let mut all = TOPICS.iter().flat_map(|(_, suggestions)| *suggestions);
    all.any(|(_, question)| tr(question) == text)
}
