//! The process list, as in WinMon's Processes tab.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};

use eframe::egui::{
    self, Align, Button, Color32, Frame, Key, Label, Layout, Rect, RichText, Role, Sense, Shape,
    Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use egui_extras::{Column, TableBuilder};
use resourcemon_collectors::Identity;
use resourcemon_core::{
    App, Metric, ProcessKey, ProcessQuery, ProcessSample, Row, Rows, Signature, SortKey,
    SystemSample, Usage, View, arrange, descendants,
};

use crate::{
    activity::{CPU_HELP, IO_HELP, Tab},
    background::Task,
    chart::below,
    control::{Choice, Controls},
    dialog, format, pictures,
    popout::{self, PopOut},
    resources::Resource,
    settings::ListChoices,
    theme, tour,
    widgets::{
        Check, Icons, Ranked, actions_bar, actions_strip, actions_switch, choose, common_actions,
        default_button, dialog_open, filters, focus_asks_for_menu, heading_notes, menu_key,
        nothing_matches, pick, pinned_background, pinned_note, row_item, row_lines, row_menu,
        sort_heading,
    },
};
use crate::{
    lang::{mark, tr},
    tf,
};

const ROW: f32 = 36.0;
/// Why the folder of a program cannot be opened.
pub const NO_LOCATION: &str = mark("The location of its file is not known.");
/// Samples kept for the small charts.
const RECENT: usize = 60;
/// Readings of a second jump, so the list shows their mean over this many seconds, as WinMon does.
pub const AVERAGE_SECONDS: f64 = 5.0;
/// Each is a window of its own.
const MAX_POPOUTS: usize = 8;
const HISTORY: f32 = 120.0;
/// What the title of the first column needs with both notes.
const NOTES: f32 = 240.0;
const NAME: f32 = 190.0;

/// The readings in the order of their columns, with the width of each. A narrow window leaves out the last ones of
/// [`LEAVE_OUT`] first.
const COLUMNS: [(SortKey, &str, f32); 8] = [
    (SortKey::Cpu, "CPU", 66.0),
    (SortKey::Gpu, "GPU", 62.0),
    (SortKey::Memory, mark("Memory"), 84.0),
    (SortKey::GpuMemory, mark("GPU mem"), 84.0),
    (SortKey::Io, "I/O", 84.0),
    (SortKey::Network, mark("Network"), 84.0),
    (SortKey::Threads, mark("Threads"), 70.0),
    (SortKey::Handles, mark("Handles"), 76.0),
];
const LEAVE_OUT: [SortKey; 6] = [
    SortKey::Handles,
    SortKey::Threads,
    SortKey::GpuMemory,
    SortKey::Network,
    SortKey::Io,
    SortKey::Gpu,
];

/// Processor and GPU use, bytes read and written per second, and then what [`Recent::values`] names. Not a number means
/// unavailable.
type Point = [f32; 9];

/// What the last minute was like for each running process.
#[derive(Default)]
pub struct Recent {
    times: VecDeque<f64>,
    processes: HashMap<ProcessKey, VecDeque<Point>>,
}

#[derive(Clone)]
enum Selected {
    Process(Box<ProcessSample>),
    Program(Arc<str>),
}

impl Selected {
    /// The process `host` while it runs, or else all of the program.
    fn of(name: &Arc<str>, host: Option<ProcessKey>, processes: &[ProcessSample]) -> Self {
        let host = host.and_then(|key| processes.iter().find(|process| process.key == key));
        host.map_or_else(
            || Self::Program(name.clone()),
            |host| Self::Process(Box::new(host.clone())),
        )
    }

    fn is(&self, process: &ProcessSample, view: View) -> bool {
        match self {
            Self::Process(selected) => view != View::Grouped && selected.key == process.key,
            Self::Program(name) => view == View::Grouped && *name == process.name,
        }
    }

    /// The name of the program.
    fn name(&self) -> &Arc<str> {
        match self {
            Self::Process(process) => &process.name,
            Self::Program(name) => name,
        }
    }
}

/// What to do with a process or with all processes of a program.
enum Action {
    Properties,
    Copy,
    Ask,
    Pin,
    PopOut,
    /// Opens a new rule about it.
    Watch,
    OpenLocation,
    ShowIn(Tab),
    Control(Choice),
    End,
    EndTree,
}

enum Dialog {
    /// The private part follows a moment later.
    Properties(Selected, Option<Facts>),
    End {
        title: String,
        /// Each with its name.
        processes: Vec<(ProcessKey, String)>,
        problem: Option<String>,
    },
}

#[derive(Default)]
pub struct ProcessPage {
    /// Whether Ask AI can be asked, and a question for it.
    pub can_ask: bool,
    pub asked: Option<String>,
    /// The mean load of the processor over [`AVERAGE_SECONDS`], as the readings of processes are.
    pub total_cpu: Option<f32>,
    /// What a new capture rule shall be about.
    pub watch: Option<(Metric, String)>,
    /// Whether the selected program is in the lists of connections and of usage.
    pub elsewhere: [bool; 2],
    /// Another list that should show a program.
    pub leave_for: Option<(Tab, Arc<str>)>,
    pub actions_hidden: bool,
    /// Whether the selected row still has to be brought into view.
    reveal: bool,
    /// Whether that needs more rows than the list may have.
    pub needs_all: bool,
    /// Whether a key asked for the menu of the selected row, until that is drawn.
    menu_asked: bool,
    query: ProcessQuery,
    /// `None` after the list or query changes, so that they are worked out only when shown.
    rows: Option<Rows>,
    pub recent: Recent,
    selected: Option<Selected>,
    dialog: Option<Dialog>,
    /// What only Properties and Copy details show.
    identity: Task<Facts>,
    /// Whose identity that is.
    identified: Option<ProcessKey>,
    /// What to copy once `identity` is there.
    copying: Option<Selected>,
    /// The last frame that showed the list.
    drawn: u64,
    popouts: Vec<PopOut>,
    pub controls: Controls,
    /// Also for the other lists.
    pub icons: Icons,
}

impl Recent {
    /// For how many values a chart has room.
    pub const POINTS: usize = RECENT;

    /// Takes in the readings of one pass and puts their recent mean in their place.
    fn smooth(&mut self, processes: &mut [ProcessSample], elapsed: f64) {
        self.times.push_back(elapsed);
        if self.times.len() > RECENT {
            self.times.pop_front();
        }
        let times = self.times.iter().rev();
        let window = times.take_while(|time| elapsed - **time < AVERAGE_SECONDS);
        let window = window.count();
        let mut before = std::mem::take(&mut self.processes);
        for process in processes {
            let mut points = before.remove(&process.key).unwrap_or_default();
            let usage = &mut process.usage;
            let or_missing = |value: Option<f64>| value.map_or(f32::NAN, |value| value as f32);
            let value = |key: SortKey| or_missing(key.value(usage));
            points.push_back([
                value(SortKey::Cpu),
                value(SortKey::Gpu),
                or_missing(usage.read),
                or_missing(usage.write),
                value(SortKey::Network),
                value(SortKey::Memory),
                value(SortKey::GpuMemory),
                value(SortKey::Threads),
                value(SortKey::Handles),
            ]);
            if points.len() > RECENT {
                points.pop_front();
            }
            let mean = |index: usize| {
                let values = points.iter().rev().take(window).map(|point| point[index]);
                let known = values.filter(|value| value.is_finite());
                let (sum, count) = known.fold((0.0, 0), |(sum, n), value| (sum + value, n + 1));
                (count > 0).then_some(sum / count as f32)
            };
            usage.cpu = mean(0);
            usage.gpu = mean(1);
            usage.read = mean(2).map(f64::from);
            usage.write = mean(3).map(f64::from);
            self.processes.insert(process.key, points);
        }
    }

    /// The unsmoothed readings of these processes together with their times, the oldest first.
    fn moments(&self, keys: &[ProcessKey]) -> Vec<(f64, Usage)> {
        let recent: Vec<_> = keys
            .iter()
            .filter_map(|key| self.processes.get(key))
            .collect();
        let known = |value: f32| Some(value).filter(|value| value.is_finite());
        let mut moments = Vec::new();
        for (back, elapsed) in self.times.iter().rev().enumerate() {
            let points = recent
                .iter()
                .filter_map(|points| points.iter().rev().nth(back));
            let usages: Vec<Usage> = points
                .map(|[cpu, gpu, read, write, ..]| Usage {
                    cpu: known(*cpu),
                    gpu: known(*gpu),
                    read: known(*read).map(f64::from),
                    write: known(*write).map(f64::from),
                    ..Default::default()
                })
                .collect();
            let Some(usage) = popout::total(usages.iter()) else {
                break;
            };
            moments.push((*elapsed, usage));
        }
        moments.reverse();
        moments
    }

    /// What these processes used together of what the list is sorted by, the newest last. Processor time stands for a name
    /// and an ID. Not a number where nothing is known.
    pub fn values(&self, sort: SortKey, keys: impl Iterator<Item = ProcessKey>) -> Vec<f32> {
        let parts = match sort {
            SortKey::Name | SortKey::Pid | SortKey::Cpu => 0..1,
            SortKey::Gpu => 1..2,
            SortKey::Io => 2..4,
            SortKey::Network => 4..5,
            SortKey::Memory => 5..6,
            SortKey::GpuMemory => 6..7,
            SortKey::Threads => 7..8,
            SortKey::Handles => 8..9,
        };
        // As in the column, the busiest process stands for all of them.
        let join = if sort == SortKey::Gpu {
            f32::max
        } else {
            |a, b| a + b
        };
        let mut sums: Vec<f32> = Vec::new();
        for points in keys.filter_map(|key| self.processes.get(&key)) {
            sums.resize(sums.len().max(points.len()), f32::NAN);
            for (sum, point) in sums.iter_mut().zip(points.iter().rev()) {
                for value in point[parts.clone()]
                    .iter()
                    .filter(|value| value.is_finite())
                {
                    *sum = if sum.is_finite() {
                        join(*sum, *value)
                    } else {
                        *value
                    };
                }
            }
        }
        sums.reverse();
        sums
    }
}

impl ProcessPage {
    pub fn invalidate(&mut self) {
        self.rows = None;
    }

    /// Takes in a new list. Call it once for each pass.
    pub fn observe(
        &mut self,
        processes: Option<&mut Vec<ProcessSample>>,
        system: &SystemSample,
        interval: Duration,
    ) {
        self.invalidate();
        if let Some(processes) = processes {
            self.recent.smooth(processes, system.elapsed);
            self.controls.observe(processes);
            for popout in &mut self.popouts {
                let members: Vec<_> = processes
                    .iter()
                    .filter(|process| {
                        popout.id == process_id(process.key)
                            || popout.id == popout::program_id(&process.name)
                    })
                    .collect();
                let total = popout::total(members.iter().map(|process| &process.usage));
                let keys: Vec<_> = members.iter().map(|process| process.key).collect();
                if let Some((elapsed, mut usage)) = self.recent.moments(&keys).pop() {
                    usage.memory = total.as_ref().and_then(|total| total.memory);
                    usage.gpu_memory = total.as_ref().and_then(|total| total.gpu_memory);
                    let mut sample = popout::sample(elapsed, &usage, system.memory.total);
                    sample.time = system.time;
                    popout.push(sample, interval);
                }
                popout.update(total);
            }
            let query = &mut self.query;
            if !query.closed.is_empty() {
                let running: HashSet<_> = processes.iter().map(|process| process.key).collect();
                query.closed.retain(|key| running.contains(key));
            }
        }
    }

    pub fn has_popouts(&self) -> bool {
        !self.popouts.is_empty()
    }

    /// Shows the windows that follow one process or program each.
    pub fn show_popouts(&mut self, ctx: &egui::Context) {
        self.popouts.retain_mut(|popout| popout.show(ctx));
    }

    /// Follows the process of a service, or a program with this name.
    pub fn pop_out_of_list(
        &mut self,
        ctx: &egui::Context,
        name: &Arc<str>,
        host: Option<ProcessKey>,
        processes: &[ProcessSample],
    ) {
        self.pop_out(ctx, &Selected::of(name, host, processes), processes);
    }

    pub fn ask_about(&mut self, about: &str) {
        self.asked = Some(tf!(
            "What is {about}, and is what it uses right now normal?",
            about
        ));
    }

    fn pop_out(&mut self, ctx: &egui::Context, selected: &Selected, processes: &[ProcessSample]) {
        let members = members(selected, processes);
        let Some(face) = face(members.iter().copied()) else {
            return;
        };
        let (id, details) = match selected {
            Selected::Process(process) => (
                process_id(process.key),
                format!("PID {} · {}", process.key.pid, process.name),
            ),
            Selected::Program(name) => (
                popout::program_id(name),
                tf!("All processes of {name}", name),
            ),
        };
        if let Some(open) = self.popouts.iter().find(|popout| popout.id == id) {
            open.focus(ctx);
            return;
        }
        if self.popouts.len() >= MAX_POPOUTS {
            self.popouts.remove(0);
        }
        let mut popout = PopOut::new(id, face.title().to_owned(), details);
        let keys: Vec<_> = members.iter().map(|process| process.key).collect();
        for (elapsed, usage) in self.recent.moments(&keys) {
            // Whether something is missing between these is not known, so nothing is joined over a long time.
            popout.push(popout::sample(elapsed, &usage, 0), Duration::from_secs(5));
        }
        popout.update(popout::total(members.iter().map(|process| &process.usage)));
        self.popouts.push(popout);
    }

    pub fn set_pinned(&mut self, pinned: &[String]) {
        self.query.pinned = pinned.iter().map(|name| name.as_str().into()).collect();
        self.invalidate();
    }

    pub fn pinned(&self) -> Vec<String> {
        let mut pinned: Vec<String> = self
            .query
            .pinned
            .iter()
            .map(|name| name.to_string())
            .collect();
        pinned.sort_unstable();
        pinned
    }

    pub fn sort(&self) -> SortKey {
        self.query.sort
    }

    pub fn restore(&mut self, lists: &ListChoices) {
        self.query.set_sort(lists.sort);
        self.query.view = lists.view;
        self.query.windowed_only = lists.apps_only;
        self.query.pinned_only = lists.pinned_only;
        self.invalidate();
    }

    pub fn remember(&self, lists: &mut ListChoices) {
        lists.sort = self.query.sort;
        lists.view = self.query.view;
        lists.apps_only = self.query.windowed_only;
        lists.pinned_only = self.query.pinned_only;
    }

    /// The name of the selected program, or of the program that the selected process runs.
    pub fn selected_program(&self) -> Option<&Arc<str>> {
        self.selected.as_ref().map(Selected::name)
    }

    /// Selects one process, or a program with all its processes together, and brings it into view.
    pub fn look_for(&mut self, name: &str, host: Option<ProcessKey>, processes: &[ProcessSample]) {
        let target = Selected::of(&name.into(), host, processes);
        self.reveal = true;
        self.query.view = match target {
            // In the tree, a closed branch could hide it.
            Selected::Process(_) => View::Individual,
            Selected::Program(_) => View::Grouped,
        };
        self.query.pinned_only = false;
        self.query.windowed_only = false;
        self.selected = Some(target);
        self.invalidate();
    }

    /// What to search for.
    pub fn set_filter(&mut self, filter: &str) {
        if self.query.filter != filter {
            filter.clone_into(&mut self.query.filter);
            self.invalidate();
        }
    }

    /// How many rows to show at most. Zero means all.
    pub fn set_top(&mut self, top: usize) {
        let top = (top > 0).then_some(top);
        if self.query.top != top {
            self.query.top = top;
            self.invalidate();
        }
    }

    pub fn selected_key(&self) -> Option<ProcessKey> {
        match &self.selected {
            Some(Selected::Process(process)) => Some(process.key),
            _ => None,
        }
    }

    /// Selects the verified lifetime and keeps filters that still show it.
    pub fn reveal_process(&mut self, process: &ProcessSample) {
        self.query.view = View::Individual;
        self.query.windowed_only &= process.windowed == Some(true);
        self.query.pinned_only &= self.query.pinned.contains(&process.name);
        self.selected = Some(Selected::Process(Box::new(process.clone())));
        self.reveal = true;
        self.invalidate();
    }

    pub fn show(&mut self, ui: &mut Ui, processes: Option<&[ProcessSample]>) {
        let Some(processes) = processes else {
            ui.label(tr("The process list is not available right now."));
            return;
        };
        self.controls(ui, processes);
        let query = &self.query;
        let rows = self.rows.take();
        let rows = rows.unwrap_or_else(|| arrange(processes, query));

        let (mut moved, branch) = self.keyboard(ui, &rows.shown, processes);
        if self.reveal
            && let Some(selected) = &self.selected
        {
            let view = self.query.view;
            let mut shown = rows.shown.iter();
            moved = shown.position(|row| selected.is(&processes[row.members[0]], view));
            self.needs_all = moved.is_none() && rows.others.is_some();
            self.reveal = self.needs_all;
        }
        // Follow the selected process with its newest readings while it runs.
        if let Some(Selected::Process(selected)) = &mut self.selected
            && let Some(latest) = processes.iter().find(|process| process.key == selected.key)
        {
            **selected = latest.clone();
        }
        let mut action = None;
        if let Some(selected) = self.selected.clone() {
            egui::Panel::bottom("selected-process")
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new())
                .show(ui, |ui| action = self.action_bar(ui, &selected, processes));
        }
        let none = rows.shown.is_empty() && rows.ended.is_empty();
        let changed = if none && !processes.is_empty() {
            nothing_matches(ui);
            None
        } else {
            self.table(ui, &rows, processes, moved, &mut action)
        };
        if let Some(changed) = changed.or(branch) {
            match changed {
                Change::Sort(key) => self.query.set_sort(key),
                Change::Branch(key) => {
                    if !self.query.closed.remove(&key) {
                        self.query.closed.insert(key);
                    }
                }
                Change::Pin(name) => self.toggle_pin(&name),
            }
        } else {
            // Nothing changed, so the next frame can use them again.
            self.rows = Some(rows);
        }
        if let Some(action) = action {
            self.act(ui, action, processes);
        }
        self.dialogs(ui, processes);
    }

    fn controls(&mut self, ui: &mut Ui, processes: &[ProcessSample]) {
        let before = (
            self.query.sort,
            self.query.view,
            self.query.windowed_only,
            self.query.pinned_only,
        );
        let query = &mut self.query;
        filters(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let mut sort = query.sort;
            let choices = COLUMNS.iter().map(|(key, ..)| *key);
            let choices = choices.chain([SortKey::Name, SortKey::Pid]);
            let choices: Vec<_> = choices.map(|key| (key, sort_name(key))).collect();
            let list = pick(ui, tr("Sort by"), &mut sort, &choices);
            tour::place(ui.ctx(), tour::Place::Sort, list.rect);
            if sort != query.sort {
                query.set_sort(sort);
            }
            if processes.iter().any(|process| process.windowed.is_some()) {
                ui.add(Check::new(&mut query.windowed_only, tr("Apps only")))
                    .on_hover_text(tr("Only processes with a window"));
            }
            ui.add(Check::new(&mut query.pinned_only, tr("Pinned only")));
            for (view, name, help) in [
                (
                    View::Individual,
                    tr("Individual"),
                    tr("One row for each process"),
                ),
                (View::Grouped, tr("Grouped"), tr("One row for each program")),
                (
                    View::Tree,
                    tr("Tree"),
                    tr("Each process below the one that started it"),
                ),
            ] {
                choose(ui, &mut query.view, view, name).on_hover_text(help);
            }
            let mut total = Usage::default();
            for process in processes {
                total.add(&process.usage);
            }
            let mut text = tf!(
                "Processes {count}",
                count = format::count(processes.len() as u64)
            );
            for (name, value) in [
                (tr("Threads"), total.threads),
                (tr("Handles"), total.handles),
            ] {
                if let Some(value) = value {
                    text += &format!("  ·  {name} {}", format::count(value.into()));
                }
            }
            let text = RichText::new(text).small().weak();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(Label::new(text).truncate());
            });
        });
        let after = (
            self.query.sort,
            self.query.view,
            self.query.windowed_only,
            self.query.pinned_only,
        );
        if before != after {
            self.invalidate();
        }
        if before.1 != after.1 {
            // A process and its program are different things to end.
            self.selected = None;
        }
    }

    /// Processor time that no process accounts for.
    fn unattributed(&self, processes: &[ProcessSample]) -> Option<f32> {
        let known = processes.iter().filter_map(|process| process.usage.cpu);
        let known = known.reduce(|a, b| a + b)?;
        Some((self.total_cpu? - known).max(0.0))
    }

    fn select(&mut self, row: &Row, processes: &[ProcessSample]) {
        let process = &processes[row.members[0]];
        self.selected = Some(if self.query.view == View::Grouped {
            Selected::Program(process.name.clone())
        } else {
            Selected::Process(Box::new(process.clone()))
        });
    }

    /// Moves the selection with the arrow keys, which also close and open branches, opens Properties with Enter, and asks
    /// with Delete whether to end what is selected.
    /// Returns the row to bring into view.
    fn keyboard(
        &mut self,
        ui: &Ui,
        rows: &[Row],
        processes: &[ProcessSample],
    ) -> (Option<usize>, Option<Change>) {
        let busy = ui.memory(|memory| memory.focused().is_some()) || dialog_open(ui.ctx());
        if busy || rows.is_empty() || egui::Popup::is_any_open(ui.ctx()) {
            return (None, None);
        }
        let pressed = |key| ui.input(|input| input.key_pressed(key));
        let view = self.query.view;
        let selected = self.selected.as_ref();
        let current = selected.and_then(|selected| {
            let mut rows = rows.iter();
            rows.position(|row| selected.is(&processes[row.members[0]], view))
        });
        self.menu_asked = current.is_some() && (self.menu_asked || ui.input_mut(menu_key));
        if self.menu_asked {
            return (current, None);
        }
        if pressed(Key::Enter) && current.is_some() {
            self.act(ui, Action::Properties, processes);
            return (None, None);
        }
        if pressed(Key::Delete) && current.is_some() {
            self.act(ui, Action::End, processes);
            return (None, None);
        }
        let (left, right) = (pressed(Key::ArrowLeft), pressed(Key::ArrowRight));
        if left != right
            && let Some(row) = current.map(|at| &rows[at])
            && row.open == Some(left)
        {
            let key = processes[row.members[0]].key;
            return (None, Some(Change::Branch(key)));
        }
        let (up, down) = (pressed(Key::ArrowUp), pressed(Key::ArrowDown));
        if up == down {
            return (None, None);
        }
        let next = match current {
            Some(row) if up => row.saturating_sub(1),
            Some(row) => (row + 1).min(rows.len() - 1),
            None => 0,
        };
        self.select(&rows[next], processes);
        (Some(next), None)
    }

    fn table(
        &mut self,
        ui: &mut Ui,
        rows: &Rows,
        processes: &[ProcessSample],
        scroll_to: Option<usize>,
        action: &mut Option<Action>,
    ) -> Option<Change> {
        let columns = columns(
            processes.iter().map(|process| &process.usage),
            ui.available_width(),
        );
        let width: f32 = columns.iter().map(|(.., width)| width + 8.0).sum();
        let room = ui.available_width() - width;
        let history = room - NAME >= HISTORY;
        // The notes in the title of the first column need more room than the names.
        let history_width = (room - NOTES).clamp(HISTORY - 50.0, HISTORY);
        let right = Layout::right_to_left(Align::Center);
        // The small charts show what the list is sorted by.
        let charted = match self.query.sort {
            SortKey::Name | SortKey::Pid => SortKey::Cpu,
            key => key,
        };
        let color = theme::palette(ui).chart.of(match charted {
            SortKey::Gpu | SortKey::GpuMemory => Resource::Gpu,
            SortKey::Memory => Resource::Memory,
            SortKey::Io => Resource::Disk(0),
            SortKey::Network => Resource::Network,
            _ => Resource::Cpu,
        });
        let mut change = None;
        let below = ui.painter().add(Shape::Noop);
        let mut table = TableBuilder::new(ui)
            .id_salt("processes")
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink(false)
            // Otherwise rows cover the action bar in a low panel.
            .min_scrolled_height(0.0)
            .column(Column::remainder().clip(true));
        if history {
            table = table.column(Column::exact(history_width));
        }
        for (.., width) in &columns {
            table = table.column(Column::exact(*width));
        }
        // All small charts have the same scale, so that they can be compared.
        let mut peak = 0.0_f32;
        let query = self.query.clone();
        let is_pinned = |row: &Row| query.pinned.contains(&processes[row.members[0]].name);
        let ended = rows.ended.len();
        let count = rows.shown.len() + ended + usize::from(rows.others.is_some());
        // A pinned branch of the tree stays whole.
        let mut shown = rows.shown.iter();
        let above = shown.position(|row| row.depth == 0 && !is_pinned(row));
        let above = above.unwrap_or(rows.shown.len());
        // Those that do not run come last among the pinned ones.
        let ranked = Ranked::new(above + ended, count, query.pinned_only);
        if let Some(row) = scroll_to {
            let before = if row < above { 0 } else { ended };
            table = table.scroll_to_row(ranked.place(row + before), None);
        }
        let unattributed = self.unattributed(processes);
        let mut pinned_area = Rect::NOTHING;
        let mut lines = Vec::new();
        let table = table
            .header(26.0, |mut header| {
                let mut sorted = |ui: &mut Ui, key, name| {
                    let help = match key {
                        SortKey::Cpu => tr(CPU_HELP),
                        SortKey::Gpu => tr("Use of its busiest GPU engine."),
                        SortKey::Memory => {
                            tr("Memory in use, including what it shares with others.")
                        }
                        SortKey::GpuMemory => tr("GPU memory that it uses."),
                        SortKey::Io => tr(IO_HELP),
                        SortKey::Network => {
                            tr("Sent and received. Only the background service can count it.")
                        }
                        SortKey::Handles => {
                            tr("Open files, windows and other objects of the system.")
                        }
                        _ => "",
                    };
                    if sort_heading(
                        ui,
                        name,
                        (query.sort == key).then_some(query.descending),
                        help,
                    ) {
                        change = Some(Change::Sort(key));
                    }
                };
                header.col(|ui| {
                    sorted(ui, SortKey::Name, tr("Process"));
                    let help = tr("Processor time that no process in the list accounts for, such as that of the system itself and of processes that ended.");
                    let color = theme::palette(ui).weak;
                    let rest = unattributed.map(|rest| {
                        let percent = format::percent(Some(rest));
                        (tf!("{percent} unattributed", percent), color, help)
                    });
                    let pinned = rows.shown.iter().filter(|row| is_pinned(row)).count();
                    heading_notes(ui, rest.into_iter().chain(pinned_note(ui, pinned + ended)));
                });
                if history {
                    header.col(|ui| {
                        let help = tf!(
                            "{name} in the last 60 readings, all on one scale. It follows the order of the list.",
                            name = sort_name(charted)
                        );
                        ui.label(tr("History")).on_hover_text(help);
                    });
                }
                for (key, name, _) in &columns {
                    header.col(|ui| {
                        ui.with_layout(right, |ui| sorted(ui, *key, tr(name)));
                    });
                }
            })
            .body(|body| {
                let mut charts: Vec<(egui::Painter, Color32, Vec<f32>, egui::Response)> = Vec::new();
                body.heterogeneous_rows(ranked.heights(count, ROW), |mut line| {
                    let Some(at) = ranked.at(line.index()) else {
                        ranked.line(&mut line, sort_name(query.sort));
                        lines.push(line.response().rect.bottom());
                        return;
                    };
                    if let Some(name) = at.checked_sub(above).and_then(|at| rows.ended.get(at)) {
                        line.col(|ui| {
                            ui.visuals_mut().weak_text_color = Some(theme::palette(ui).header_weak);
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if pin(ui, true, name) {
                                change = Some(Change::Pin(name.clone()));
                            }
                            // The place of an icon.
                            ui.add_space(26.0);
                            two_lines(ui, name, tr("Not running"), true);
                        });
                        if history {
                            line.col(|_| ());
                        }
                        for _ in &columns {
                            line.col(|ui| {
                                ui.with_layout(right, |ui| ui.weak(format::MISSING));
                            });
                        }
                        let response = line.response();
                        let label = format!("{name} · {}", tr("Not running"));
                        row_item(&response, None, &label, Vec::new);
                        lines.push(response.rect.bottom());
                        pinned_area |= response.rect;
                        return;
                    }
                    let row = if at < above { at } else { at - ended };
                    let Some(row) = rows.shown.get(row) else {
                        if let Some(others) = &rows.others {
                            line.col(|ui| {
                                ui.add_space(26.0);
                                let text =
                                    tf!("Other processes ({count})", count = others.members.len());
                                ui.label(RichText::new(text).weak());
                            });
                            if history {
                                line.col(|_| ());
                            }
                            for (key, ..) in &columns {
                                let value = format::usage_text(*key, key.value(&others.usage));
                                line.col(|ui| {
                                    ui.with_layout(right, |ui| ui.weak(value));
                                });
                            }
                            lines.push(line.response().rect.bottom());
                        }
                        return;
                    };
                    let members = row.members.iter().map(|index| &processes[*index]);
                    let process = face(members.clone()).unwrap_or(&processes[row.members[0]]);
                    let selected = self.selected.as_ref();
                    let selected = selected.is_some_and(|selected| selected.is(process, query.view));
                    line.set_selected(selected);
                    line.col(|ui| {
                        if ranked.is_pinned(at) {
                            ui.visuals_mut().weak_text_color = Some(theme::palette(ui).header_weak);
                        }
                        let state = window_state(members);
                        if let Some(changed) = self.name(ui, row, process, state) {
                            change = Some(changed);
                        }
                    });
                    if history {
                        let keys = row.members.iter().map(|index| processes[*index].key);
                        let values = self.recent.values(charted, keys);
                        peak = values.iter().copied().fold(peak, f32::max);
                        let mut place = None;
                        let (_, cell) = line.col(|ui| {
                            let area = ui.max_rect().shrink2(vec2(4.0, 6.0));
                            let color = on_selection(ui).unwrap_or(color);
                            place = Some((ui.painter().with_clip_rect(area), color));
                        });
                        if let Some((painter, color)) = place {
                            charts.push((painter, color, values, cell));
                        }
                    }
                    for (key, ..) in &columns {
                        let value = format::usage_text(*key, key.value(&row.usage));
                        let (_, cell) = line.col(|ui| {
                            ui.with_layout(right, |ui| {
                                ui.add(Label::new(value).selectable(false));
                            });
                        });
                        if *key == SortKey::Gpu
                            && let Some(engine) = &row.usage.gpu_engine
                        {
                            cell.on_hover_text(format!("{} · {engine}", tr("Busiest engine")));
                        }
                    }
                    let response = line.response();
                    row_item(&response, Some(selected), &row_name(row, process), || {
                        let columns = columns.iter();
                        let value = |key: SortKey| format::usage_text(key, key.value(&row.usage));
                        columns.map(|(key, name, _)| (tr(name), value(*key))).collect()
                    });
                    lines.push(response.rect.bottom());
                    if ranked.is_pinned(at) {
                        pinned_area |= response.rect;
                    }
                    let asked = selected && std::mem::take(&mut self.menu_asked)
                        || focus_asks_for_menu(&response);
                    if response.clicked() || response.secondary_clicked() || asked {
                        self.select(row, processes);
                    }
                    if response.double_clicked() {
                        *action = Some(Action::Properties);
                    }
                    row_menu(&response, asked, |ui| {
                        if let Some(selected) = &self.selected
                            && let Some(chosen) = self.menu(ui, selected, processes)
                        {
                            *action = Some(chosen);
                        }
                    });
                });
                // Drawn last, when the scale of all of them is known.
                let top = chart_top(charted, peak);
                let range = format::usage_text(charted, Some(top.into()));
                let range = format!("{} · 0 – {range}", sort_name(charted));
                for (painter, color, values, cell) in charts {
                    small_chart(&painter, &values, RECENT, top, color);
                    cell.on_hover_text(&range);
                }
            });
        pinned_background(ui, below, table.inner_rect, pinned_area);
        row_lines(ui, table.inner_rect, &lines);
        change
    }

    /// The pin, icon, title and details of a row.
    fn name(
        &mut self,
        ui: &mut Ui,
        row: &Row,
        process: &ProcessSample,
        state: Option<&str>,
    ) -> Option<Change> {
        let mut change = None;
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(row.depth.min(12) as f32 * 14.0);
        if self.query.view == View::Tree && branch(ui, row.open, process.title()) {
            change = Some(Change::Branch(process.key));
        }
        let pinned = self.query.pinned.contains(&process.name);
        if pin(ui, pinned, &process.name) {
            change = Some(Change::Pin(process.name.clone()));
        }
        self.icons.show(ui, process.program.as_deref(), 20.0);
        let title = if row.members.len() > 1 {
            format!("{} ×{}", process.title(), row.members.len())
        } else {
            process.title().to_owned()
        };
        let mut details = if row.members.len() > 1 {
            tf!("{count} processes", count = row.members.len())
        } else {
            format!("PID {}", process.key.pid)
        };
        details += state.unwrap_or_default();
        two_lines(ui, &title, &details, false);
        change
    }

    fn toggle_pin(&mut self, name: &Arc<str>) {
        let pinned = &mut self.query.pinned;
        if !pinned.remove(name) {
            pinned.insert(name.clone());
        }
        self.invalidate();
    }

    /// The selected process and what can be done with it.
    fn action_bar(
        &mut self,
        ui: &mut Ui,
        selected: &Selected,
        processes: &[ProcessSample],
    ) -> Option<Action> {
        let members = members(selected, processes);
        let known = match selected {
            Selected::Process(process) => Some(&**process),
            Selected::Program(_) => face(members.iter().copied()),
        };
        let running = !members.is_empty();
        let (title, details) = match selected {
            Selected::Process(process) => (
                process.title().to_owned(),
                if running {
                    format!("PID {} · {}", process.key.pid, process.name)
                } else {
                    tf!("PID {pid} has ended", pid = process.key.pid)
                },
            ),
            Selected::Program(name) => (
                known.map_or(&**name, ProcessSample::title).to_owned(),
                if running {
                    tf!("{count} processes · {name}", count = members.len(), name)
                } else {
                    tf!("{name} has ended", name)
                },
            ),
        };
        if self.actions_hidden {
            actions_strip(ui, &title, &details, &mut self.actions_hidden);
            return None;
        }
        let mut action = None;
        actions_bar(ui, |ui| {
            actions_switch(ui, &mut self.actions_hidden);
            ui.separator();
            let [copy, properties] = common_actions(ui, |ui| {
                if let Some(chosen) = self.menu(ui, selected, processes) {
                    action = Some(chosen);
                }
            });
            if copy {
                action = Some(Action::Copy);
            }
            if properties {
                action = Some(Action::Properties);
            }
            let program = known.and_then(|process| process.program.as_deref());
            self.icons.show_named(ui, program, &title, &details, None);
        });
        action
    }

    /// The menu of a row, which the action bar has too.
    fn menu(
        &self,
        ui: &mut Ui,
        selected: &Selected,
        processes: &[ProcessSample],
    ) -> Option<Action> {
        let members = members(selected, processes);
        let first = face(members.iter().copied());
        let mut action = None;
        // With why it cannot be chosen now, if so.
        let mut item = |ui: &mut Ui, reason: Option<&str>, name: &str, chosen: Action| {
            let button = ui.add_enabled(reason.is_none(), Button::new(name));
            if button.clicked() {
                action = Some(chosen);
                ui.close();
            }
            if let Some(reason) = reason {
                button.on_disabled_hover_text(reason);
            }
        };
        item(ui, None, tr("Properties"), Action::Properties);
        item(ui, None, tr("Copy details"), Action::Copy);
        let ended = first.is_none().then(|| tr("It is no longer running."));
        let located = first.is_some_and(|process| process.program.is_some());
        let unknown = (!located).then(|| tr(NO_LOCATION));
        let reason = ended.or(unknown);
        item(ui, reason, tr("Open file location"), Action::OpenLocation);
        item(ui, ended, tr("Pop-out monitor"), Action::PopOut);
        for ((tab, name, reason), there) in [
            (
                Tab::Connections,
                tr("Show in Connections"),
                tr("No connections of it are known."),
            ),
            (
                Tab::Usage,
                tr("Show in Usage"),
                tr("There are no usage readings of it yet."),
            ),
        ]
        .into_iter()
        .zip(self.elsewhere)
        {
            if Tab::available().any(|(one, _)| one == tab) {
                item(ui, (!there).then_some(reason), name, Action::ShowIn(tab));
            }
        }
        if self.can_ask {
            item(ui, None, tr("Ask AI…"), Action::Ask);
        }
        item(ui, None, tr("Add auto capture rule…"), Action::Watch);
        let pin = if self.query.pinned.contains(selected.name()) {
            tr("Unpin")
        } else {
            tr("Pin")
        };
        item(ui, None, pin, Action::Pin);
        let mut chosen = None;
        ui.separator();
        match selected {
            Selected::Process(process) => {
                if cfg!(windows) && first.is_some() {
                    let menu =
                        ui.menu_button(tr("Control"), |ui| self.controls.menu(ui, process.key));
                    chosen = menu.inner.flatten().map(Action::Control);
                }
                item(ui, ended, tr("End process…"), Action::End);
                item(ui, ended, tr("End process tree…"), Action::EndTree);
            }
            Selected::Program(_) => {
                let name = if members.len() > 1 {
                    tr("End group…")
                } else {
                    tr("End process…")
                };
                item(ui, ended, name, Action::End);
            }
        }
        action.or(chosen)
    }

    fn act(&mut self, ui: &Ui, action: Action, processes: &[ProcessSample]) {
        let Some(selected) = self.selected.clone() else {
            return;
        };
        let members = members(&selected, processes);
        match action {
            Action::Properties => {
                self.identify(ui, &selected);
                self.copying = None;
                self.dialog = Some(Dialog::Properties(selected, None));
            }
            Action::Copy if matches!(selected, Selected::Program(_)) => {
                let properties = properties(&selected, processes, None);
                ui.ctx().copy_text(dialog::as_text(&properties));
            }
            Action::Copy => {
                self.identify(ui, &selected);
                self.copying = Some(selected);
            }
            Action::Ask => {
                let about = match &selected {
                    Selected::Process(process) => {
                        format!("{} (PID {})", process.name, process.key.pid)
                    }
                    Selected::Program(name) => name.to_string(),
                };
                self.ask_about(&about);
            }
            Action::Pin => {
                self.toggle_pin(selected.name());
            }
            Action::PopOut => self.pop_out(ui.ctx(), &selected, processes),
            Action::Watch => {
                self.watch = Some((Metric::ProgramExit, selected.name().to_string()));
            }
            Action::ShowIn(tab) => self.leave_for = Some((tab, selected.name().clone())),
            Action::OpenLocation => {
                let face = face(members.iter().copied());
                if let Some(program) = face.and_then(|face| face.program.as_ref()) {
                    open_location(&program.path);
                }
            }
            Action::Control(choice) => {
                if let Some(process) = members.first() {
                    self.controls.choose(process, choice);
                }
            }
            Action::End => self.dialog = Some(ask_to_end(&selected, processes, false)),
            Action::EndTree => self.dialog = Some(ask_to_end(&selected, processes, true)),
        }
    }

    /// Reads the private part of one process.
    fn identify(&mut self, ui: &Ui, selected: &Selected) {
        if let Selected::Process(process) = selected {
            let key = process.key;
            let read = move || {
                Ok(Facts {
                    identity: resourcemon_collectors::identity(key),
                    signature: Some(resourcemon_collectors::signature(key)),
                })
            };
            self.identity.start(ui.ctx(), read);
            self.identified = Some(key);
        }
    }

    fn dialogs(&mut self, ui: &mut Ui, processes: &[ProcessSample]) {
        // Who left the list may have copied something else since.
        let frame = ui.ctx().cumulative_frame_nr();
        if frame > std::mem::replace(&mut self.drawn, frame) + 1 {
            self.copying = None;
        }
        if let Some(result) = self.identity.take() {
            let facts = result.unwrap_or_default();
            // By now another one can be open.
            let its = |selected: &Selected| matches!(selected, Selected::Process(process) if Some(process.key) == self.identified);
            if let Some(selected) = self.copying.take_if(|selected| its(selected)) {
                let properties = properties(&selected, processes, Some(&facts));
                ui.ctx().copy_text(dialog::as_text(&properties));
            } else if let Some(Dialog::Properties(selected, place)) = &mut self.dialog
                && its(selected)
            {
                *place = Some(facts);
            }
        }
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let modal = dialog::modal(ui.ctx(), egui::Id::unique("process dialog"));
        let modal = modal.show(ui.ctx(), |ui| {
            ui.set_width(420.0);
            match dialog {
                Dialog::Properties(selected, identity) => {
                    let properties = properties(selected, processes, identity.as_ref());
                    let copied = || dialog::as_text(&properties);
                    dialog::properties(ui, tr("Properties"), &properties, copied)
                }
                Dialog::End {
                    title,
                    processes,
                    problem,
                } => end_dialog(ui, title, processes, problem),
            }
        });
        if modal.inner || modal.should_close() {
            self.dialog = None;
        }
    }

    /// The programs that were busiest at a moment in the past.
    pub fn show_recorded(&self, ui: &mut Ui, sample: &SystemSample, when: &str) {
        let key = match self.query.sort {
            SortKey::Name | SortKey::Pid | SortKey::Threads | SortKey::Handles => SortKey::Cpu,
            key => key,
        };
        recorded(ui, sample, key, when);
    }
}

/// The busiest programs of one moment, ranked by `key`.
pub fn recorded(ui: &mut Ui, sample: &SystemSample, key: SortKey, when: &str) {
    let text = tf!("The busiest programs at {when}. Others are added up.", when);
    ui.label(RichText::new(text).small().weak());
    let (apps, columns) = busiest(sample, key);
    let right = Layout::right_to_left(Align::Center);
    let mut table = TableBuilder::new(ui)
        .id_salt("recorded")
        .cell_layout(Layout::left_to_right(Align::Center))
        .auto_shrink(false)
        .column(Column::remainder().clip(true));
    for (.., width) in &columns {
        table = table.column(Column::exact(*width));
    }
    let mut lines = Vec::new();
    let table = table
        .header(26.0, |mut header| {
            header.col(|ui| {
                ui.strong(tr("Program"));
            });
            for (_, name, _) in &columns {
                header.col(|ui| {
                    ui.with_layout(right, |ui| ui.strong(tr(name)));
                });
            }
        })
        .body(|body| {
            body.rows(26.0, apps.len(), |mut line| {
                let app = apps[line.index()];
                line.col(|ui| {
                    ui.add(Label::new(title(app)).truncate());
                });
                for (key, ..) in &columns {
                    line.col(|ui| {
                        let value = format::usage_text(*key, app.value(*key));
                        ui.with_layout(right, |ui| ui.label(value));
                    });
                }
                let response = line.response();
                row_item(&response, None, &title(app), || {
                    let value = |key: SortKey| format::usage_text(key, app.value(key));
                    let columns = columns.iter();
                    columns
                        .map(|(key, name, _)| (tr(name), value(*key)))
                        .collect()
                });
                lines.push(response.rect.bottom());
            });
        });
    row_lines(ui, table.inner_rect, &lines);
}

/// The programs that a sample keeps, the busiest first, and the columns that any of them has.
fn busiest(
    sample: &SystemSample,
    key: SortKey,
) -> (Vec<&App>, Vec<&'static (SortKey, &'static str, f32)>) {
    let mut apps: Vec<_> = sample.apps.top.iter().collect();
    apps.sort_by(|a, b| b.value(key).total_cmp_or_last(a.value(key)));
    apps.extend(&sample.apps.rest);
    let kept = COLUMNS.iter().filter(|(key, ..)| {
        let mut apps = apps.iter();
        apps.any(|app| app.value(*key).is_some())
    });
    let columns = kept.collect();
    (apps, columns)
}

fn title(app: &App) -> String {
    if app.name.is_empty() {
        tf!("Other processes ({processes})", processes = app.processes)
    } else if app.processes > 1 {
        format!("{} ×{}", app.name, app.processes)
    } else {
        app.name.to_string()
    }
}

/// What [`recorded`] shows, as text for a table.
pub fn recorded_text(sample: &SystemSample, key: SortKey) -> String {
    let (apps, columns) = busiest(sample, key);
    if apps.is_empty() {
        return String::new();
    }
    let mut text = tr("Program").to_owned();
    for (_, name, _) in &columns {
        text += &format!("\t{}", tr(name));
    }
    for app in apps {
        text += &format!("\n{}", title(app));
        for (key, ..) in &columns {
            text += &format!("\t{}", format::usage_text(*key, app.value(*key)));
        }
    }
    text + "\n"
}

enum Change {
    Sort(SortKey),
    Branch(ProcessKey),
    Pin(Arc<str>),
}

trait TotalOrLast {
    fn total_cmp_or_last(self, other: Self) -> std::cmp::Ordering;
}

impl TotalOrLast for Option<f64> {
    /// Missing readings are the smallest.
    fn total_cmp_or_last(self, other: Self) -> std::cmp::Ordering {
        let known = |value: Self| value.unwrap_or(-1.0);
        known(self).total_cmp(&known(other))
    }
}

fn process_id(key: ProcessKey) -> String {
    format!(
        "process {pid} {started}",
        pid = key.pid,
        started = key.started
    )
}

/// The process that represents all processes of a program. Windows does not describe every one of them.
fn face<'a>(
    mut members: impl Iterator<Item = &'a ProcessSample> + Clone,
) -> Option<&'a ProcessSample> {
    let first = members.clone().next();
    members.find(|process| process.program.is_some()).or(first)
}

/// The running processes that a selection stands for.
fn members<'a>(selected: &Selected, processes: &'a [ProcessSample]) -> Vec<&'a ProcessSample> {
    let chosen = |process: &&ProcessSample| match selected {
        Selected::Process(selected) => selected.key == process.key,
        Selected::Program(name) => *name == process.name,
    };
    processes.iter().filter(chosen).collect()
}

/// The question before processes end. `tree` includes those that the selected one started.
fn ask_to_end(selected: &Selected, processes: &[ProcessSample], tree: bool) -> Dialog {
    let members = members(selected, processes);
    let keys: Vec<ProcessKey> = match selected {
        Selected::Process(process) if tree => descendants(processes, process.key),
        _ => members.iter().map(|process| process.key).collect(),
    };
    let named = keys.into_iter().filter_map(|key| {
        let process = processes.iter().find(|process| process.key == key)?;
        Some((key, format!("{} (PID {})", process.title(), key.pid)))
    });
    let title = match selected {
        Selected::Process(process) => process.title(),
        Selected::Program(name) => {
            face(members.iter().copied()).map_or(&**name, |face| face.title())
        }
    };
    Dialog::End {
        title: title.to_owned(),
        processes: named.collect(),
        problem: None,
    }
}

/// The columns to show: those with readings on this system, as many as fit beside the names.
fn columns<'a>(
    usages: impl Iterator<Item = &'a Usage> + Clone,
    width: f32,
) -> Vec<(SortKey, &'static str, f32)> {
    let known = |key: SortKey| usages.clone().any(|usage| key.value(usage).is_some());
    let mut columns: Vec<_> = COLUMNS
        .into_iter()
        .filter(|(key, ..)| matches!(key, SortKey::Cpu | SortKey::Memory) || known(*key))
        .collect();
    for left_out in LEAVE_OUT {
        let used: f32 = columns.iter().map(|(.., width)| width + 8.0).sum();
        if used + NAME <= width {
            break;
        }
        columns.retain(|(key, ..)| *key != left_out);
    }
    columns
}

/// What is only read for the process that someone looks at.
#[derive(Default)]
struct Facts {
    identity: Identity,
    /// `None` if nothing could be read.
    signature: Option<Signature>,
}

/// What only one process has.
fn process_properties(
    process: &ProcessSample,
    running: bool,
    processes: &[ProcessSample],
    facts: Option<&Facts>,
) -> Vec<(&'static str, String)> {
    let status = if running { tr("Running") } else { tr("Ended") };
    let mut list = vec![
        (tr("Name"), process.title().to_owned()),
        (tr("Process"), process.name.to_string()),
        ("PID", process.key.pid.to_string()),
        (tr("Status"), status.into()),
    ];
    if let Some(started) = resourcemon_collectors::started(process.key) {
        list.push((tr("Started"), format::date_and_time(started)));
    }
    if let Some(pid) = process.parent {
        // An ID that was used again belongs to a process that started later than the child.
        let parent = processes
            .iter()
            .find(|parent| parent.key.pid == pid && parent.key.started <= process.key.started);
        let parent = parent.map_or(tr("has ended"), |parent| parent.title());
        list.push((tr("Started by"), format!("{parent} (PID {pid})")));
    }
    if let Some(private) = process.private {
        list.push((tr("Private memory"), format::bytes(Some(private))));
    }
    let private = |value: fn(&Identity) -> &Option<String>| match facts {
        Some(facts) => value(&facts.identity)
            .clone()
            .unwrap_or(tr("Not available").into()),
        None => tr("Reading…").into(),
    };
    let mut user = private(|identity| &identity.user);
    if let Some(Facts { identity, .. }) = facts {
        if let Some(session) = identity.session {
            user += &format!(" · {} {session}", tr("Session"));
        }
        if let Some(elevated) = identity.elevated {
            user += " · ";
            user += if elevated {
                tr("Elevated")
            } else {
                tr("Not elevated")
            };
        }
    }
    list.push((tr("User"), user));
    list.push((
        tr("Command line"),
        private(|identity| &identity.command_line),
    ));
    list
}

fn signature_text(signature: &Signature) -> String {
    match signature {
        Signature::Valid(Some(signer)) => tf!("Valid, by {signer}", signer),
        Signature::Valid(None) => tr("Valid").into(),
        Signature::Missing => tr("Not signed").into(),
        Signature::Invalid => tr("Not valid: changed, or signed by someone unknown").into(),
        Signature::Unknown => tr("Not available").into(),
    }
}

/// Everything known about a process, or about all processes of a program.
/// The private part of one process is only in the answer when it is handed over.
fn properties(
    selected: &Selected,
    processes: &[ProcessSample],
    facts: Option<&Facts>,
) -> Vec<(&'static str, String)> {
    let members = members(selected, processes);
    let mut usage = Usage::default();
    for member in &members {
        usage.add(&member.usage);
    }
    let mut list = Vec::new();
    let program = match selected {
        Selected::Process(process) => {
            list = process_properties(process, !members.is_empty(), processes, facts);
            if members.is_empty() {
                usage = process.usage.clone();
            }
            process.program.clone()
        }
        Selected::Program(name) => {
            let first = face(members.iter().copied());
            let title = first.map_or(&**name, |first| first.title());
            list.push((tr("Name"), title.to_owned()));
            list.push((tr("Processes"), format!("{} × {name}", members.len())));
            first.and_then(|first| first.program.clone())
        }
    };
    if let Some(program) = program {
        let file_version = program.file_version.clone();
        let file_version = file_version.filter(|_| program.file_version != program.version);
        let texts = [
            (tr("Publisher"), program.publisher.clone()),
            (tr("Version"), program.version.clone()),
            (tr("File version"), file_version),
            (tr("File"), Some(program.path.to_string())),
        ];
        let known = texts.into_iter();
        list.extend(known.filter_map(|(name, text)| Some((name, text?))));
        if let Some(signature) = facts.and_then(|facts| facts.signature.as_ref()) {
            list.push((tr("Signature"), signature_text(signature)));
        }
    }
    for (key, name, _) in COLUMNS {
        if let Some(value) = key.value(&usage) {
            list.push((tr(name), format::usage_text(key, Some(value))));
        }
        if key == SortKey::Gpu
            && let Some(engine) = &usage.gpu_engine
        {
            list.push((tr("Busiest engine"), engine.to_string()));
        }
    }
    if let (Some(read), Some(write)) = (usage.read, usage.write) {
        let text = tf!(
            "{rate} read, {rate2} written",
            rate = format::rate(Some(read)),
            rate2 = format::rate(Some(write))
        );
        list.push((tr("Transfers"), text));
    }
    list
}

/// Asks before ending processes. Returns whether to close the dialog.
fn end_dialog(
    ui: &mut Ui,
    title: &str,
    processes: &[(ProcessKey, String)],
    problem: &mut Option<String>,
) -> bool {
    const LISTED: usize = 10;
    let heading = RichText::new(tf!("End {title}?", title)).font(theme::semibold(18.0));
    ui.label(heading);
    ui.add_space(8.0);
    ui.label(tr("Work that is not saved can be lost. This ends:"));
    ui.add_space(4.0);
    for (_, name) in processes.iter().take(LISTED) {
        ui.label(RichText::new(name).weak());
    }
    if let Some(more) = processes.len().checked_sub(LISTED).filter(|more| *more > 0) {
        ui.label(RichText::new(tf!("and {more} more", more)).weak());
    }
    if let Some(problem) = problem {
        ui.add_space(6.0);
        ui.label(RichText::new(problem.as_str()).color(theme::palette(ui).critical));
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let cancel = default_button(ui, tr("Cancel")).clicked();
        let name = if processes.len() == 1 {
            tr("End process").into()
        } else {
            tf!("End {count} processes", count = processes.len())
        };
        let button = Button::new(name).stroke(Stroke::new(1.0, theme::palette(ui).critical));
        if ui
            .add_enabled(problem.is_none() && !processes.is_empty(), button)
            .clicked()
        {
            let keys: Vec<ProcessKey> = processes.iter().map(|(key, _)| *key).collect();
            match resourcemon_collectors::end_processes(&keys) {
                Ok(()) => return true,
                Err((key, reason)) => {
                    let name = processes.iter().find(|(other, _)| *other == key);
                    let name = name.map_or(tr("A process"), |(_, name)| name);
                    *problem = Some(tf!("{name} could not be ended: {reason}.", name, reason));
                }
            }
        }
        cancel
    })
    .inner
}

/// Whether a program has a window, and whether one of them stopped answering.
fn window_state<'a>(members: impl Iterator<Item = &'a ProcessSample>) -> Option<&'static str> {
    let states =
        members.filter_map(|process| Some((process.hung == Some(true), process.windowed?)));
    states.max().map(|state| match state {
        (true, _) => tr(" · Not responding"),
        (_, true) => tr(" · Windowed"),
        _ => tr(" · Background"),
    })
}

/// Waits for a program on a thread. On Linux and macOS it would otherwise stay in the list of processes once it ended.
fn started(program: std::io::Result<std::process::Child>) -> std::io::Result<()> {
    let mut program = program?;
    std::thread::spawn(move || program.wait());
    Ok(())
}

/// Opens a file, a folder, a page or a part of the system's settings with the program that the system has for it.
/// Returns whether that started.
pub fn open(target: impl AsRef<std::ffi::OsStr>) -> bool {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let opened = std::process::Command::new(program).arg(target).spawn();
    started(opened)
        .inspect_err(|error| tracing::warn!("not opened: {error}"))
        .is_ok()
}

/// Shows a file in the file manager.
pub fn open_location(path: &str) {
    use std::process::Command;
    #[cfg(windows)]
    let opened = {
        use std::os::windows::process::CommandExt;
        // The one form Explorer accepts. A path on Windows cannot contain quotes.
        let argument = format!("/select,\"{path}\"");
        Command::new("explorer.exe").raw_arg(argument).spawn()
    };
    #[cfg(target_os = "macos")]
    let opened = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let opened = {
        let folder = std::path::Path::new(path).parent();
        Command::new("xdg-open").args(folder).spawn()
    };
    if let Err(error) = started(opened) {
        tracing::warn!("file manager not opened: {error}");
    }
}

/// What screen readers call a row.
fn row_name(row: &Row, process: &ProcessSample) -> String {
    match row.members.len() {
        0 | 1 => format!("{} · PID {}", process.title(), process.key.pid),
        count => format!("{} · {}", process.title(), tf!("{count} processes", count)),
    }
}

/// The color that is readable on a selected row, if this is one.
pub fn on_selection(ui: &Ui) -> Option<Color32> {
    ui.visuals().override_text_color
}

/// Fills the painter's area, which has room for so many `points`. The newest value is at the right. There is a gap where
/// a value is not a number.
pub fn small_chart(
    painter: &egui::Painter,
    values: &[f32],
    points: usize,
    peak: f32,
    color: Color32,
) {
    let area = painter.clip_rect().shrink(1.0);
    let step = area.width() / (points - 1) as f32;
    let first = points.saturating_sub(values.len());
    let point = |(index, value): (usize, &f32)| {
        let x = area.left() + step * (first + index) as f32;
        pos2(x, area.bottom() - area.height() * (value / peak).min(1.0))
    };
    let values: Vec<_> = values.iter().enumerate().collect();
    for part in values.split(|(_, value)| !value.is_finite()) {
        let line: Vec<_> = part.iter().copied().map(point).collect();
        painter.add(below(&line, area.bottom(), color.gamma_multiply(0.2)));
        painter.add(Shape::line(line, Stroke::new(1.0, color)));
    }
}

/// The arrow that opens or closes a branch, or its room where there is none. Returns whether it was clicked.
/// Screen readers also read the `name` of the row.
pub fn branch(ui: &mut Ui, open: Option<bool>, name: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::click());
    let Some(open) = open else { return false };
    let label = if open {
        tr("Close branch")
    } else {
        tr("Open branch")
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{label}: {name}")));
    let center = rect.center();
    let points = if open {
        [vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)]
    } else {
        [vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)]
    };
    let points = points.map(|point| center + point).to_vec();
    let line = Stroke::new(1.5, ui.visuals().text_color());
    ui.painter().add(Shape::line(points, line));
    response.clicked()
}

/// Where the scale of the small charts ends, a little above their `peak` as in WinMon.
fn chart_top(sort: SortKey, peak: f32) -> f32 {
    match sort {
        SortKey::Cpu | SortKey::Gpu => ((peak * 11.0).ceil() / 10.0).clamp(0.1, 100.0),
        _ => (peak * 1.1).max(1.0),
    }
}

fn sort_name(key: SortKey) -> &'static str {
    match key {
        SortKey::Pid => "PID",
        _ => {
            let column = COLUMNS.iter().find(|(one, ..)| *one == key);
            tr(column.map_or(mark("Name"), |(_, name, _)| name))
        }
    }
}

/// The title and the details of a row, one below the other.
fn two_lines(ui: &mut Ui, title: &str, details: &str, faint: bool) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(2.0);
        // Selecting text would swallow clicks on the row.
        let mut title = theme::snug(ui, title, 14.0);
        if faint {
            title = title.weak();
        }
        ui.add(Label::new(title).selectable(false).truncate());
        let mut details = theme::snug(ui, details, 10.0);
        if on_selection(ui).is_none() {
            details = details.weak();
        }
        ui.add(Label::new(details).selectable(false).truncate());
    });
}

/// A pin, filled when it is set. Returns whether it was clicked.
pub fn pin(ui: &mut Ui, pinned: bool, name: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::click());
    let label = format!("{} {name}", if pinned { tr("Unpin") } else { tr("Pin") });
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, pinned, &label));
    let palette = theme::palette(ui);
    let color = if let Some(color) = on_selection(ui) {
        color
    } else if pinned || response.hovered() || response.has_focus() {
        palette.accent
    } else {
        palette.weak
    };
    let center = rect.center();
    pictures::pin(ui.painter(), center, color);
    if pinned {
        let head = Rect::from_center_size(center - vec2(0.0, 3.0), vec2(5.0, 6.0));
        ui.painter().rect_filled(head, 1, color);
    }
    response.on_hover_text(label).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, cpu: Option<f32>) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, started: 1 },
            usage: Usage {
                cpu,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn a_pinned_program_that_does_not_run_can_be_unpinned() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut page = ProcessPage::default();
        page.set_pinned(&["a.exe".into(), "gone.exe".into()]);
        let list = [named(1, "a.exe", None), named(2, "b.exe", None)];
        let mut harness = Harness::builder()
            .with_size(vec2(1000.0, 400.0))
            .build_ui_state(
                move |ui, page: &mut ProcessPage| page.show(ui, Some(&list)),
                page,
            );
        harness.run();
        let top = |name: &str| harness.get_by_label(name).rect().top();
        assert!(top("Pin b.exe") > top("Unpin gone.exe"));
        assert!(top("Unpin gone.exe") > top("Unpin a.exe"));
        harness.get_by_label("gone.exe · Not running");
        harness.get_by_label("Unpin gone.exe").click();
        harness.run();
        assert!(harness.query_by_label("Unpin gone.exe").is_none());
        assert_eq!(harness.state().pinned(), ["a.exe"]);
    }

    #[test]
    fn another_list_leads_to_the_one_process_that_it_is_about() {
        let all = [named(1, "host.exe", None), named(2, "host.exe", None)];
        let mut page = ProcessPage::default();
        page.look_for("host.exe", Some(all[1].key), &all);
        assert_eq!(page.selected_key(), Some(all[1].key));
        assert!(page.query.view == View::Individual);
        // It ended, or the item is about the whole program.
        for (host, left) in [(Some(all[1].key), &all[..1]), (None, &all[..])] {
            page.look_for("host.exe", host, left);
            assert_eq!(page.selected_key(), None);
            assert!(page.query.view == View::Grouped);
            assert_eq!(
                page.selected_program().map(|name| &**name),
                Some("host.exe")
            );
        }
    }

    #[test]
    fn the_menu_ends_a_group_only_where_there_is_one() {
        use egui_kittest::{
            Harness,
            kittest::{NodeT, Queryable},
        };
        let list = [
            named(1, "a.exe", None),
            named(2, "a.exe", None),
            named(3, "b.exe", None),
        ];
        for (name, end, enabled) in [
            ("a.exe", "End group…", true),
            ("b.exe", "End process…", true),
            ("gone.exe", "End process…", false),
        ] {
            let page = ProcessPage::default();
            let selected = Selected::Program(name.into());
            let mut harness = Harness::new_ui(|ui| {
                page.menu(ui, &selected, &list);
            });
            harness.run();
            let end = harness.get_by_label(end);
            assert_eq!(end.accesskit_node().is_disabled(), !enabled, "{name}");
            let location = harness.get_by_label("Open file location");
            assert!(location.accesskit_node().is_disabled(), "not known");
            location.hover();
            harness.run_steps(20);
            let reason = if enabled {
                "The location of its file is not known."
            } else {
                "It is no longer running."
            };
            harness.get_by_label(reason);
        }
    }

    #[test]
    fn readings_are_the_mean_of_five_seconds() {
        let mut recent = Recent::default();
        let mut cpu = |elapsed: f64, value| {
            let mut processes = [process(1, value)];
            recent.smooth(&mut processes, elapsed);
            processes[0].usage.cpu
        };
        assert_eq!(cpu(0.0, None), None, "missing is not zero");
        assert_eq!(cpu(1.0, Some(4.0)), Some(4.0));
        assert_eq!(cpu(2.0, Some(8.0)), Some(6.0));
        assert_eq!(cpu(6.5, Some(0.0)), Some(4.0), "the first ones are too old");
        for second in 10..200 {
            cpu(second.into(), Some(1.0));
        }
        assert_eq!(recent.processes[&process(1, None).key].len(), RECENT);
        assert_eq!(recent.times.len(), RECENT);

        recent.smooth(&mut [process(2, Some(3.0))], 200.0);
        assert_eq!(recent.processes.len(), 1, "ended processes are forgotten");
    }

    #[test]
    fn a_pop_out_follows_its_program_and_notices_the_end() {
        let mut page = ProcessPage::default();
        let second = Duration::from_secs(1);
        let system = |elapsed| SystemSample {
            elapsed,
            ..Default::default()
        };
        let mut pair = vec![process(1, Some(1.0)), process(2, Some(5.0))];
        page.observe(Some(&mut pair), &system(0.0), second);
        let program = Selected::Program("".into());
        page.pop_out(&egui::Context::default(), &program, &pair);
        page.pop_out(&egui::Context::default(), &program, &pair);
        assert_eq!(page.popouts.len(), 1, "one window for each target");
        let mut one = vec![process(1, Some(3.0))];
        page.observe(Some(&mut one), &system(1.0), second);
        page.observe(Some(&mut Vec::new()), &system(2.0), second);
        let popout = &page.popouts[0];
        assert_eq!(popout.cpu(), [6.0, 3.0], "nothing is added after the end");
        assert!(!popout.running());
    }

    fn named(pid: u32, name: &str, parent: Option<u32>) -> ProcessSample {
        ProcessSample {
            name: name.into(),
            parent,
            ..process(pid, Some(1.0))
        }
    }

    /// Only actions that ask or tell. Ending, and opening a folder, are left out.
    #[test]
    fn actions_ask_before_they_end_anything_and_tell_the_rest_of_the_app() {
        let all = [
            named(1, "a.exe", None),
            named(2, "b.exe", Some(1)),
            named(3, "a.exe", Some(2)),
        ];
        let mut page = ProcessPage::default();
        let act = |page: &mut ProcessPage, selected: &Selected, action: fn() -> Action| {
            page.selected = Some(selected.clone());
            let mut output = egui::Context::default().run_ui(Default::default(), |ui| {
                page.act(ui, action(), &all);
            });
            output.textures_delta.clear();
            output.platform_output.commands
        };
        let program = Selected::Program("a.exe".into());
        let first = Selected::Process(Box::new(all[0].clone()));
        let pids = |page: &ProcessPage| -> Vec<u32> {
            let Some(Dialog::End { processes, .. }) = &page.dialog else {
                panic!("nobody was asked");
            };
            processes.iter().map(|(key, _)| key.pid).collect()
        };
        act(&mut page, &program, || Action::End);
        assert_eq!(pids(&page), [1, 3]);
        act(&mut page, &first, || Action::End);
        assert_eq!(pids(&page), [1]);
        act(&mut page, &first, || Action::EndTree);
        assert_eq!(pids(&page), [3, 2, 1], "those that it started come first");

        act(&mut page, &first, || Action::Ask);
        assert!(page.asked.take().unwrap().contains("a.exe (PID 1)"));
        act(&mut page, &program, || Action::Ask);
        assert!(!page.asked.take().unwrap().contains("PID"));
        act(&mut page, &program, || Action::Watch);
        assert_eq!(page.watch, Some((Metric::ProgramExit, "a.exe".into())));
        act(&mut page, &program, || Action::ShowIn(Tab::Usage));
        assert_eq!(page.leave_for, Some((Tab::Usage, "a.exe".into())));
        act(&mut page, &program, || Action::Pin);
        assert!(page.query.pinned.contains("a.exe"));
        let copied = act(&mut page, &program, || Action::Copy);
        assert!(matches!(&copied[..], [egui::OutputCommand::CopyText(text)]
            if text.contains("Processes: 2 × a.exe")));
        act(&mut page, &program, || Action::Properties);
        assert!(matches!(page.dialog, Some(Dialog::Properties(..))));
        page.selected = None;
        page.dialog = None;
        let mut output = egui::Context::default().run_ui(Default::default(), |ui| {
            page.act(ui, Action::End, &all);
        });
        output.textures_delta.clear();
        assert!(page.dialog.is_none(), "nothing is selected");
    }

    #[test]
    fn details_are_copied_only_while_the_list_is_there() {
        let processes = [process(1, None)];
        let copies = |away: bool| {
            let ctx = egui::Context::default();
            let mut page = ProcessPage::default();
            let frame = |shown: bool, page: &mut ProcessPage| {
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    if shown {
                        page.dialogs(ui, &processes);
                    }
                });
                output.textures_delta.clear();
                !output.platform_output.commands.is_empty()
            };
            frame(true, &mut page);
            page.copying = Some(Selected::Process(processes[0].clone().into()));
            page.identified = Some(processes[0].key);
            frame(!away, &mut page);
            page.identity = Task::done(Ok(Facts::default()));
            frame(true, &mut page)
        };
        assert!(copies(false) && !copies(true));
    }

    #[test]
    fn facts_go_only_to_the_process_they_are_about() {
        use egui_kittest::Harness;
        let processes = [process(1, None), process(2, None)];
        let ended = |asked: u32| {
            let mut page = ProcessPage {
                dialog: Some(Dialog::Properties(
                    Selected::Process(processes[1].clone().into()),
                    None,
                )),
                identified: Some(processes[asked as usize - 1].key),
                ..Default::default()
            };
            page.identity = Task::done(Ok(Facts::default()));
            let list = processes.clone();
            let mut harness = Harness::new_ui_state(
                move |ui, page: &mut ProcessPage| {
                    if ui.ctx().cumulative_pass_nr() == 0 {
                        theme::install_fonts(ui.ctx());
                        return;
                    }
                    page.dialogs(ui, &list);
                },
                page,
            );
            harness.run_steps(3);
            matches!(harness.state().dialog, Some(Dialog::Properties(_, Some(_))))
        };
        assert!(!ended(1) && ended(2));
    }

    #[test]
    fn properties_tell_what_is_known_and_what_is_not() {
        let mut child = named(2, "b.exe", Some(1));
        child.private = Some(1 << 20);
        child.usage.read = Some(1e6);
        child.usage.write = Some(0.0);
        child.usage.gpu_engine = Some("VideoDecode".into());
        child.program = Some(std::sync::Arc::new(resourcemon_core::Program {
            path: "C:\\b.exe".into(),
            version: Some("5".into()),
            file_version: Some("5.1".into()),
            ..Default::default()
        }));
        let parent = named(1, "a.exe", None);
        let selected = Selected::Process(Box::new(child.clone()));
        let of = |processes: &[ProcessSample], facts: Option<&Facts>, name: &str| {
            let list = properties(&selected, processes, facts);
            let found = list.into_iter().find(|(known, _)| *known == name);
            found.map(|(_, text)| text)
        };
        let both = [parent.clone(), child.clone()];
        assert_eq!(of(&both, None, "Status").as_deref(), Some("Running"));
        assert_eq!(of(&both, None, "User").as_deref(), Some("Reading…"));
        assert_eq!(
            of(&both, None, "Private memory").as_deref(),
            Some("1.0 MiB")
        );
        assert_eq!(of(&both, None, "File").as_deref(), Some("C:\\b.exe"));
        assert_eq!(
            of(&both, None, "Busiest engine").as_deref(),
            Some("VideoDecode")
        );
        assert_eq!(of(&both, None, "File version").as_deref(), Some("5.1"));
        assert_eq!(of(&both, None, "Signature"), None);
        let user = |session, elevated| {
            let identity = Identity {
                user: Some("ann".into()),
                session,
                elevated,
                ..Default::default()
            };
            let facts = Facts {
                identity,
                ..Default::default()
            };
            of(&both, Some(&facts), "User").unwrap()
        };
        assert_eq!(user(Some(0), Some(false)), "ann · Session 0 · Not elevated");
        assert_eq!(user(None, None), "ann");
        assert!(of(&both, None, "Transfers").unwrap().contains("read"));
        let known = |processes: &[_]| of(processes, None, "Started by").unwrap();
        assert_eq!(known(&both), "a.exe (PID 1)");
        assert_eq!(known(&[]), "has ended (PID 1)");
        assert_eq!(of(&[], None, "Status").as_deref(), Some("Ended"));
        let mut later = parent;
        later.key.started = 9;
        assert_eq!(
            known(&[later]),
            "has ended (PID 1)",
            "the ID was used again"
        );
        for (signature, text) in [
            (
                Signature::Valid(Some("Someone".into())),
                "Valid, by Someone",
            ),
            (Signature::Valid(None), "Valid"),
            (Signature::Missing, "Not signed"),
            (
                Signature::Invalid,
                "Not valid: changed, or signed by someone unknown",
            ),
            (Signature::Unknown, "Not available"),
        ] {
            let facts = Facts {
                signature: Some(signature),
                ..Default::default()
            };
            let shown = of(&both, Some(&facts), "Signature");
            assert_eq!(shown.as_deref(), Some(text));
            let user = of(&both, Some(&facts), "User");
            assert_eq!(user.as_deref(), Some("Not available"));
        }
    }

    #[test]
    fn small_charts_add_up_from_the_newest_reading() {
        let mut recent = Recent::default();
        recent.smooth(&mut [process(1, Some(1.0))], 0.0);
        recent.smooth(&mut [process(1, Some(2.0)), process(2, Some(5.0))], 1.0);
        let keys = [1, 2].map(|pid| process(pid, None).key);
        assert_eq!(recent.values(SortKey::Name, keys.into_iter()), [1.0, 7.0]);
        // The first pass knows no processor time.
        recent.smooth(&mut [process(3, None)], 2.0);
        recent.smooth(&mut [process(3, Some(4.0))], 3.0);
        let new = recent.values(SortKey::Cpu, [process(3, None).key].into_iter());
        assert!(new[0].is_nan() && new[1] == 4.0, "{new:?}");
    }

    #[test]
    fn small_charts_show_what_the_list_is_sorted_by() {
        let mut two = [process(1, Some(1.0)), process(2, Some(2.0))];
        for (process, n) in two.iter_mut().zip([1_u8, 2]) {
            process.usage = Usage {
                cpu: Some(n.into()),
                gpu: Some(10.0 * f32::from(n)),
                gpu_engine: None,
                memory: Some(100 * u64::from(n)),
                gpu_memory: Some(1_000 * u64::from(n)),
                read: Some(0.25),
                write: Some(0.5),
                received: Some(3.0),
                sent: None,
                threads: Some(n.into()),
                handles: Some(5 * u32::from(n)),
            };
        }
        let keys = two.each_ref().map(|process| process.key);
        let mut recent = Recent::default();
        recent.smooth(&mut two, 0.0);
        for (sort, both) in [
            (SortKey::Cpu, 3.0),
            // The busiest one, as in the column.
            (SortKey::Gpu, 20.0),
            (SortKey::Memory, 300.0),
            (SortKey::GpuMemory, 3_000.0),
            (SortKey::Io, 1.5),
            (SortKey::Network, 6.0),
            (SortKey::Threads, 3.0),
            (SortKey::Handles, 15.0),
        ] {
            assert_eq!(recent.values(sort, keys.into_iter()), [both], "{sort:?}");
        }
        let tops = [
            (SortKey::Cpu, 0.0),
            (SortKey::Gpu, 99.0),
            (SortKey::Memory, 0.0),
        ];
        assert_eq!(
            tops.map(|(sort, peak)| chart_top(sort, peak)),
            [0.1, 100.0, 1.0]
        );
    }

    #[test]
    fn narrow_windows_leave_out_columns_and_missing_readings_have_none() {
        let full = Usage {
            cpu: Some(1.0),
            gpu: Some(1.0),
            memory: Some(1),
            gpu_memory: Some(1),
            read: Some(1.0),
            threads: Some(1),
            handles: Some(1),
            ..Default::default()
        };
        let keys = |usage: &Usage, width| -> Vec<SortKey> {
            let columns = columns([usage].into_iter(), width);
            columns.into_iter().map(|(key, ..)| key).collect()
        };
        assert_eq!(keys(&full, 1_000.0).len(), 7);
        let narrow = keys(&full, 560.0);
        assert!(narrow.len() < 8 && narrow.contains(&SortKey::Cpu));
        assert_eq!(keys(&full, 0.0), [SortKey::Cpu, SortKey::Memory]);
        let none = Usage::default();
        assert_eq!(keys(&none, 1_000.0), [SortKey::Cpu, SortKey::Memory]);
    }
}
