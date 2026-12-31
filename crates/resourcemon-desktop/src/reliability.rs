//! Crashes, unexpected shutdowns and disk errors that Windows wrote down. Read when asked for, and never saved.

use std::time::{Duration, SystemTime};

use eframe::egui::{Align, Label, Layout, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use resourcemon_core::{Event, EventKind, Events};
use resourcemon_monitor::{dates::DAY, format, report::ONLY_WINDOWS};

use crate::{
    background::Task,
    widgets::{row_item, row_lines, select},
};
use crate::{lang::tr, tf};

pub struct ReliabilityView {
    days: u32,
    /// The problems, how far the logs reach, and the days that were asked for.
    found: Option<(Events, u32)>,
    reading: Task<(Events, u32)>,
    problem: Option<String>,
}

impl Default for ReliabilityView {
    fn default() -> Self {
        Self {
            days: 7,
            found: None,
            reading: Task::default(),
            problem: None,
        }
    }
}

impl ReliabilityView {
    pub fn refresh(&mut self) {
        self.found = None;
        self.problem = None;
    }

    pub fn show(&mut self, ui: &mut Ui) {
        match self.reading.take() {
            Some(Ok(found)) => self.found = Some(found),
            Some(Err(problem)) => self.problem = Some(problem),
            None => {}
        }
        let read = self.found.as_ref().map(|(_, days)| *days);
        if read != Some(self.days) && self.problem.is_none() && !self.reading.running() {
            let days = self.days;
            self.reading.start(ui.ctx(), move || {
                let events = resourcemon_collectors::events(days * DAY, Duration::ZERO);
                let mut events = events.ok_or(tr(ONLY_WINDOWS))?;
                events.list.retain(|event| event.kind.is_problem());
                Ok((events, days))
            });
        }
        ui.horizontal(|ui| {
            let name = |days| match days {
                1 => tr("Last 24 hours"),
                7 => tr("Last 7 days"),
                _ => tr("Last 30 days"),
            };
            select(ui, tr("Period"), name(self.days).into(), |ui| {
                for days in [1, 7, 30] {
                    ui.selectable_value(&mut self.days, days, name(days));
                }
            });
            if self.reading.running() {
                ui.label(RichText::new(tr("Reading…")).weak());
            }
        });
        if let Some(problem) = &self.problem {
            ui.label(problem);
        }
        let Some((events, days)) = &self.found else {
            return;
        };
        let start = SystemTime::now().checked_sub(*days * DAY);
        ui.label(RichText::new(coverage(events, start)).weak());
        ui.add_space(6.0);
        if events.list.is_empty() {
            ui.add_space(24.0);
            ui.label(tr("Nothing was found in the records that were read."));
            return;
        }
        let mut lines = Vec::new();
        let table = TableBuilder::new(ui)
            .id_salt("reliability")
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(170.0))
            .column(Column::exact(190.0))
            .column(Column::remainder().clip(true))
            .column(Column::exact(230.0).clip(true))
            .header(24.0, |mut header| {
                for name in [tr("Time"), tr("Problem"), tr("Details"), tr("Recorded by")] {
                    header.col(|ui| {
                        ui.strong(name);
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, events.list.len(), |mut row| {
                    let event = &events.list[row.index()];
                    for text in [
                        format::date_and_time(event.time),
                        tr(event.kind.name()).into(),
                        details(event),
                        format!("{} {}", event.source, event.id),
                    ] {
                        row.col(|ui| {
                            ui.add(Label::new(&text).truncate()).on_hover_text(text);
                        });
                    }
                    let time = format::date_and_time(event.time);
                    let name = format!("{time} · {}", tr(event.kind.name()));
                    row_item(&row.response(), None, &name, || {
                        vec![(tr("Details"), details(event))]
                    });
                    lines.push(row.response().rect.bottom());
                });
            });
        row_lines(ui, table.inner_rect, &lines);
    }
}

/// The worst problems in a few lines: lost shutdowns, and what apps did most often.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn summary(events: &Events, most: usize) -> Vec<String> {
    let line = |what: String, count: usize, last: SystemTime| {
        format!("{what}  ·  {count}×  ·  {}", format::date_and_time(last))
    };
    let lost = events.list.iter();
    let lost = lost.filter(|event| event.kind == EventKind::LostPower);
    let lost: Vec<SystemTime> = lost.map(|event| event.time).collect();
    let lost = lost
        .iter()
        .max()
        .map(|last| line(tr(EventKind::LostPower.name()).into(), lost.len(), *last));
    let apps = events.recurring().into_iter().map(|group| {
        let what = format!("{}: {}", tr(group.kind.name()), group.failure.app);
        line(what, group.count, group.last)
    });
    lost.into_iter().chain(apps).take(most).collect()
}

pub fn details(event: &Event) -> String {
    let Some(failure) = &event.failure else {
        return String::new();
    };
    let mut text = failure.app.clone();
    for (before, part) in [
        (" ", &failure.app_version),
        (tr(" in "), &failure.module),
        (tr(", code "), &failure.code),
    ] {
        if !part.is_empty() {
            text += before;
            text += part;
        }
    }
    text
}

/// An empty list must not look like good news when the logs do not reach that far.
pub fn coverage(events: &Events, start: Option<SystemTime>) -> String {
    let mut text = String::from(tr(
        "From the event logs of Windows. An unexpected shutdown has the time of the next start.",
    ));
    for log in &events.logs {
        let name = &log.name;
        if log.limited {
            text += &tf!(" The {name} log holds more; these are the newest.", name);
        } else if !log.complete {
            text += &tf!(" The {name} log could not be read completely.", name);
        }
        if let Some(oldest) = log.oldest.filter(|oldest| Some(*oldest) > start) {
            let oldest = format::date_and_time(oldest);
            text += &tf!(" The {name} log starts on {oldest}.", name, oldest);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use resourcemon_core::{Failure, LogState};

    use super::*;

    #[test]
    fn tells_when_a_log_does_not_reach_back() {
        let log = |oldest, complete| LogState {
            name: "System".into(),
            complete,
            limited: false,
            oldest: Some(oldest),
        };
        let start = SystemTime::now().checked_sub(7 * DAY);
        let mut events = Events {
            logs: vec![log(SystemTime::UNIX_EPOCH, true)],
            ..Default::default()
        };
        assert!(!coverage(&events, start).contains("System log"));
        events.logs = vec![log(SystemTime::now() - DAY, false)];
        let text = coverage(&events, start);
        assert!(text.contains("starts on") && text.contains("not be read completely"));
    }

    #[test]
    fn a_summary_counts_and_puts_lost_shutdowns_first() {
        let event = |kind, app: Option<&str>| Event {
            time: SystemTime::UNIX_EPOCH,
            kind,
            source: String::new(),
            id: 0,
            failure: app.map(|app| Failure {
                app: app.into(),
                ..Default::default()
            }),
        };
        let mut events = Events::default();
        assert!(summary(&events, 3).is_empty());
        events.list = vec![
            event(EventKind::Crash, Some("b.exe")),
            event(EventKind::Hang, Some("a.exe")),
            event(EventKind::Hang, Some("a.exe")),
            event(EventKind::LostPower, None),
        ];
        let lines = summary(&events, 2);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("Unexpected shutdown  ·  1×"));
        assert!(lines[1].starts_with("App stopped responding: a.exe  ·  2×"));
    }

    #[test]
    fn problems_are_a_table_and_none_are_said_to_be_none() {
        use egui_kittest::{Harness, kittest::Queryable};
        let crash = Event {
            time: SystemTime::now(),
            kind: EventKind::Crash,
            source: "Application Error".into(),
            id: 1000,
            failure: Some(Failure {
                app: "a.exe".into(),
                ..Default::default()
            }),
        };
        let events = Events {
            list: vec![crash],
            ..Default::default()
        };
        // These days were read already, so nothing is read here.
        let view = ReliabilityView {
            found: Some((events, 7)),
            ..Default::default()
        };
        let mut harness =
            Harness::new_ui_state(|ui, view: &mut ReliabilityView| view.show(ui), view);
        harness.run();
        for text in ["Recorded by", "Details", "a.exe", "Application Error 1000"] {
            harness.get_by_label_contains(text);
        }
        harness.state_mut().reading = Task::done(Ok((Events::default(), 7)));
        harness.run();
        harness.get_by_label("Nothing was found in the records that were read.");
        assert!(harness.query_by_label("Details").is_none());
        let view = harness.state_mut();
        view.found = None;
        view.reading = Task::done(Err("not here".into()));
        harness.run();
        harness.get_by_label("not here");
        assert!(
            !harness.state().reading.running(),
            "it does not try for ever"
        );
        harness.state_mut().refresh();
        assert!(harness.state().problem.is_none());
    }

    #[test]
    fn details_leave_out_what_is_not_known() {
        let mut event = Event {
            time: SystemTime::now(),
            kind: EventKind::Crash,
            source: "Application Error".into(),
            id: 1000,
            failure: Some(Failure {
                app: "a.exe".into(),
                module: "b.dll".into(),
                ..Default::default()
            }),
        };
        assert_eq!(details(&event), "a.exe in b.dll");
        event.failure = None;
        assert_eq!(details(&event), "");
    }
}
