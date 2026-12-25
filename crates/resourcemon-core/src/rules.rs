//! Conditions that capture the last minutes or raise an alert.
//!
//! A rule fires once its condition held for its duration. It can fire again only after the reading fell clearly below
//! the limit for as long, so that a value around the limit does not fire over and over. A missing reading or a gap
//! starts the duration again and proves nothing.

use std::{collections::HashMap, ops::RangeInclusive, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{ProcessSample, Usage, group};

/// Rules about a named program that one metric can have.
pub const MAX_PROGRAMS: usize = 8;

/// What a rule watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Metric {
    /// Percent of the machine, as [`Self::Memory`], [`Self::Committed`] and [`Self::Gpu`].
    Cpu,
    Memory,
    Committed,
    /// Percent of the time that the volume was busy.
    Disk,
    SecondDisk,
    /// Milliseconds.
    DiskResponse,
    SecondDiskResponse,
    /// Megabits per second in the busier direction.
    Network,
    Gpu,
    /// Percent of one logical processor, for whichever program reaches it.
    AnyProgram,
    /// Whichever program has a window that no longer answers.
    NotResponding,
    /// Percent of one logical processor.
    ProgramCpu,
    /// Mebibytes.
    ProgramMemory,
    /// Holds once a program that ran is gone.
    ProgramExit,
    /// Free gibibytes. Holds below the limit.
    DiskSpace,
    SecondDiskSpace,
    /// Degrees Celsius.
    CpuTemperature,
    GpuTemperature,
    DiskTemperature,
    SecondDiskTemperature,
    /// Holds while the processor may not run at its full speed.
    CpuLimited,
    /// Holds while the card is as hot as its driver warns of.
    GpuHot,
}

impl Metric {
    /// Whether its rules name a program. There can be several of them.
    pub fn is_program(self) -> bool {
        matches!(
            self,
            Self::ProgramCpu | Self::ProgramMemory | Self::ProgramExit
        )
    }

    /// Whether it only notifies, because what led to it is not in the readings.
    pub fn only_alerts(self) -> bool {
        matches!(
            self,
            Self::ProgramExit | Self::DiskSpace | Self::SecondDiskSpace
        )
    }

    /// Whether it has a limit to set.
    pub fn has_limit(self) -> bool {
        !matches!(
            self,
            Self::NotResponding | Self::ProgramExit | Self::CpuLimited | Self::GpuHot
        )
    }

    /// The limits that make sense.
    pub fn limits(self) -> RangeInclusive<f64> {
        let highest = match self {
            Self::Cpu
            | Self::Memory
            | Self::Committed
            | Self::Disk
            | Self::SecondDisk
            | Self::Gpu => 100.0,
            Self::DiskResponse | Self::SecondDiskResponse => 60_000.0,
            Self::Network => 100_000.0,
            Self::AnyProgram | Self::ProgramCpu => 25_600.0,
            Self::ProgramMemory | Self::DiskSpace | Self::SecondDiskSpace => 1_048_576.0,
            Self::CpuTemperature
            | Self::GpuTemperature
            | Self::DiskTemperature
            | Self::SecondDiskTemperature => 150.0,
            Self::NotResponding | Self::ProgramExit | Self::CpuLimited | Self::GpuHot => 1.0,
        };
        0.1..=highest
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub metric: Metric,
    pub on: bool,
    pub limit: f64,
    pub seconds: u32,
    /// The name of a program, for metrics that need one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub program: String,
    /// Whether it only notifies, and captures nothing.
    #[serde(default)]
    pub alert_only: bool,
}

impl Rule {
    pub fn new(metric: Metric, limit: f64, seconds: u32) -> Self {
        Self {
            metric,
            on: false,
            limit,
            seconds,
            program: String::new(),
            alert_only: metric.only_alerts(),
        }
    }

    /// One rule for each metric that needs no program, in the order to show them. CPU is on, so that turning on the
    /// feature does something.
    pub fn defaults() -> Vec<Self> {
        let mut rules: Vec<Self> = [
            (Metric::Cpu, 90.0, 10),
            (Metric::Memory, 90.0, 30),
            (Metric::Committed, 90.0, 30),
            (Metric::Disk, 95.0, 15),
            (Metric::SecondDisk, 95.0, 15),
            (Metric::DiskResponse, 25.0, 10),
            (Metric::SecondDiskResponse, 25.0, 10),
            (Metric::Network, 50.0, 10),
            (Metric::Gpu, 95.0, 10),
            (Metric::AnyProgram, 90.0, 30),
            (Metric::NotResponding, 1.0, 3),
            (Metric::DiskSpace, 10.0, 30),
            (Metric::SecondDiskSpace, 10.0, 30),
            (Metric::CpuTemperature, 90.0, 10),
            (Metric::GpuTemperature, 85.0, 10),
            (Metric::DiskTemperature, 70.0, 30),
            (Metric::SecondDiskTemperature, 70.0, 30),
            (Metric::CpuLimited, 1.0, 10),
            (Metric::GpuHot, 1.0, 10),
        ]
        .map(|(metric, limit, seconds)| Self::new(metric, limit, seconds))
        .into();
        rules[0].on = true;
        rules
    }

    /// Replaces what does not fit, such as after a hand edit: one rule for each metric, and a few named programs.
    pub fn sanitize(rules: &[Self]) -> Vec<Self> {
        let sane = |rule: &Self, default: f64| {
            let mut rule = rule.clone();
            let limit = if rule.limit.is_finite() {
                rule.limit
            } else {
                default
            };
            let limits = rule.metric.limits();
            rule.limit = limit.clamp(*limits.start(), *limits.end());
            rule.seconds = rule.seconds.clamp(1, 300);
            rule.program = rule.program.trim().chars().take(260).collect();
            rule.alert_only |= rule.metric.only_alerts();
            rule
        };
        let mut all = Self::defaults();
        for default in &mut all {
            if let Some(rule) = rules.iter().find(|rule| rule.metric == default.metric) {
                *default = sane(rule, default.limit);
                default.program.clear();
            }
        }
        for rule in rules.iter().filter(|rule| rule.metric.is_program()) {
            let rule = sane(rule, 90.0);
            let mut same = all.iter().filter(|other| other.metric == rule.metric);
            let known = same
                .clone()
                .any(|other| is_program(&other.program, &rule.program));
            if !rule.program.is_empty() && !known && same.by_ref().count() < MAX_PROGRAMS {
                all.push(rule);
            }
        }
        all
    }
}

/// Whether a process name means the program that a rule names. The ending can be left out.
fn is_program(name: &str, wanted: &str) -> bool {
    let stem = |name: &str| {
        let end = name.len().saturating_sub(4);
        match name.get(end..) {
            Some(ending) if ending.eq_ignore_ascii_case(".exe") => name[..end].to_lowercase(),
            _ => name.to_lowercase(),
        }
    };
    stem(name) == stem(wanted)
}

/// What a rule is measured against.
pub struct Reading<'a> {
    /// Seconds that only grow.
    pub elapsed: f64,
    /// The longest expected time since the reading before.
    pub interval: Duration,
    /// The machine's value for a metric, in the unit of its limit.
    pub machine: &'a dyn Fn(Metric) -> Option<f64>,
    /// `None` when they could not be read.
    pub processes: Option<&'a [ProcessSample]>,
    pub logical_processors: usize,
}

/// A rule whose condition held for its duration.
#[derive(Debug, Clone, PartialEq)]
pub struct Fired {
    pub rule: Rule,
    /// The program that did it, if one did.
    pub program: Option<Arc<str>>,
    /// The highest value while it held, or the lowest for free space.
    pub peak: f64,
    /// When that was, in elapsed seconds.
    pub peak_at: f64,
}

/// How a value compares with its limit.
#[derive(Clone, Copy, PartialEq)]
enum Level {
    Holds,
    /// Clearly not holding.
    Clear,
    Near,
    Unknown,
}

#[derive(Debug, Clone)]
struct Run {
    /// Whether it may fire.
    armed: bool,
    seen: f64,
    holding: Option<f64>,
    clear: Option<f64>,
    peak: (f64, f64),
}

impl Run {
    fn new(armed: bool) -> Self {
        Self {
            armed,
            seen: f64::NEG_INFINITY,
            holding: None,
            clear: None,
            peak: (0.0, 0.0),
        }
    }
}

struct State {
    rule: Rule,
    fired: Option<f64>,
    machine: Run,
    /// For metrics that watch every program. Holds only those that matter now.
    programs: HashMap<Arc<str>, Run>,
}

/// Follows the readings and tells which rules fire.
#[derive(Default)]
pub struct Rules {
    states: Vec<State>,
    /// The least time between two captures by one rule.
    cooldown: f64,
}

impl Rules {
    pub fn new(rules: &[Rule], cooldown: Duration) -> Self {
        let states = rules.iter().filter(|rule| rule.on).map(|rule| State {
            // A program must be seen before its exit means anything.
            machine: Run::new(rule.metric != Metric::ProgramExit),
            rule: rule.clone(),
            fired: None,
            programs: HashMap::new(),
        });
        Self {
            states: states.collect(),
            cooldown: cooldown.as_secs_f64(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// Takes one reading, and returns the rules that it completed.
    pub fn observe(&mut self, reading: &Reading<'_>) -> Vec<Fired> {
        let per_program = |state: &State| {
            state.rule.metric.is_program()
                || matches!(
                    state.rule.metric,
                    Metric::AnyProgram | Metric::NotResponding
                )
        };
        let groups = match reading.processes {
            Some(processes) if self.states.iter().any(per_program) => Some(programs(processes)),
            _ => None,
        };
        let mut fired = Vec::new();
        for state in &mut self.states {
            let processors = reading.logical_processors as f64;
            match state.rule.metric {
                Metric::AnyProgram => {
                    let value = |usage: &Usage, _: bool| {
                        usage.cpu.map(|value| f64::from(value) * processors)
                    };
                    state.watch_all(groups.as_deref(), value, reading, self.cooldown, &mut fired);
                }
                Metric::NotResponding => {
                    let value = |_: &Usage, hung: bool| Some(f64::from(u8::from(hung)));
                    state.watch_all(groups.as_deref(), value, reading, self.cooldown, &mut fired);
                }
                metric => {
                    let value = if metric.is_program() {
                        groups.as_ref().and_then(|groups| {
                            let mut groups = groups.iter();
                            let found =
                                groups.find(|(name, ..)| is_program(name, &state.rule.program));
                            match metric {
                                Metric::ProgramExit => Some(f64::from(u8::from(found.is_none()))),
                                Metric::ProgramCpu => Some(f64::from(found?.1.cpu?) * processors),
                                _ => Some(found?.1.memory? as f64 / f64::from(1 << 20)),
                            }
                        })
                    } else {
                        (reading.machine)(metric)
                    };
                    let step = Step::new(&state.rule, reading, state.fired, self.cooldown);
                    if let Some((peak, peak_at)) = step.advance(&mut state.machine, value) {
                        state.fired = Some(reading.elapsed);
                        fired.push(Fired {
                            program: metric
                                .is_program()
                                .then(|| state.rule.program.as_str().into()),
                            rule: state.rule.clone(),
                            peak,
                            peak_at,
                        });
                    }
                }
            }
        }
        fired
    }
}

/// Each program with what it uses, and whether one of its windows hangs.
type Programs<'a> = Vec<(&'a Arc<str>, Usage, bool)>;

fn programs(processes: &[ProcessSample]) -> Programs<'_> {
    let groups = group(processes).into_iter();
    groups
        .map(|(usage, members)| {
            let hung = members
                .iter()
                .any(|index| processes[*index].hung == Some(true));
            (&processes[members[0]].name, usage, hung)
        })
        .collect()
}

impl State {
    /// Follows every program that is over the limit, or was until recently.
    fn watch_all(
        &mut self,
        programs: Option<&[(&Arc<str>, Usage, bool)]>,
        value: impl Fn(&Usage, bool) -> Option<f64>,
        reading: &Reading<'_>,
        cooldown: f64,
        fired: &mut Vec<Fired>,
    ) {
        let Some(programs) = programs else {
            // Not evidence that any of them ended.
            for run in self.programs.values_mut() {
                Step::new(&self.rule, reading, self.fired, cooldown).advance(run, None);
            }
            return;
        };
        for (name, usage, hung) in programs {
            let value = value(usage, *hung);
            let step = Step::new(&self.rule, reading, self.fired, cooldown);
            if !self.programs.contains_key(*name) {
                if step.level(value) != Level::Holds {
                    continue;
                }
                self.programs.insert((*name).clone(), Run::new(true));
            }
            let Some(run) = self.programs.get_mut(*name) else {
                continue;
            };
            if let Some((peak, peak_at)) = step.advance(run, value) {
                self.fired = Some(reading.elapsed);
                fired.push(Fired {
                    rule: self.rule.clone(),
                    program: Some((*name).clone()),
                    peak,
                    peak_at,
                });
            }
        }
        // Forget those that ended or are back to normal.
        self.programs
            .retain(|_, run| run.seen == reading.elapsed && !(run.armed && run.holding.is_none()));
    }
}

/// One rule applied to one reading.
struct Step<'a> {
    rule: &'a Rule,
    elapsed: f64,
    interval: f64,
    cooling: bool,
}

impl<'a> Step<'a> {
    fn new(rule: &'a Rule, reading: &Reading<'_>, fired: Option<f64>, cooldown: f64) -> Self {
        Self {
            rule,
            elapsed: reading.elapsed,
            interval: reading.interval.as_secs_f64(),
            cooling: fired.is_some_and(|fired| reading.elapsed - fired < cooldown),
        }
    }

    fn level(&self, value: Option<f64>) -> Level {
        let Some(value) = value.filter(|value| value.is_finite()) else {
            return Level::Unknown;
        };
        let limit = self.rule.limit;
        let (holds, clear) = match self.rule.metric {
            metric if !metric.has_limit() => (value >= 1.0, value < 1.0),
            Metric::DiskSpace | Metric::SecondDiskSpace => (value < limit, value > limit * 1.1),
            Metric::Network => (value > limit, value < limit * 0.9),
            // Never more than half the limit, so that a low one can be left again.
            _ => (value > limit, value < limit - (limit / 2.0).min(5.0)),
        };
        match (holds, clear) {
            (true, _) => Level::Holds,
            (_, true) => Level::Clear,
            _ => Level::Near,
        }
    }

    /// Returns the peak and its time when the rule fires.
    fn advance(&self, run: &mut Run, value: Option<f64>) -> Option<(f64, f64)> {
        let now = self.elapsed;
        if now - run.seen > self.interval * 2.5 || now <= run.seen {
            run.holding = None;
            run.clear = None;
        }
        run.seen = now;
        // A reading stands for the interval before it.
        let long_enough = |since: f64, seconds: u32| {
            now - since + self.interval >= f64::from(seconds) - self.interval / 2.0
        };
        match self.level(value) {
            Level::Unknown => {
                run.holding = None;
                run.clear = None;
            }
            Level::Near => {
                run.holding = None;
                run.clear = None;
            }
            Level::Clear => {
                run.holding = None;
                let since = *run.clear.get_or_insert(now);
                // Seeing a program once proves that it runs.
                run.armed |= self.rule.metric == Metric::ProgramExit
                    || long_enough(since, self.rule.seconds);
            }
            Level::Holds => {
                run.clear = None;
                let value = value.unwrap_or_default();
                let higher = match self.rule.metric {
                    Metric::DiskSpace | Metric::SecondDiskSpace => value < run.peak.0,
                    _ => value > run.peak.0,
                };
                if run.holding.is_none() || higher {
                    run.peak = (value, now);
                }
                let since = *run.holding.get_or_insert(now);
                if run.armed && !self.cooling && long_enough(since, self.rule.seconds) {
                    run.armed = false;
                    run.holding = None;
                    return Some(run.peak);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn rule(metric: Metric, limit: f64, seconds: u32) -> Rule {
        Rule {
            on: true,
            ..Rule::new(metric, limit, seconds)
        }
    }

    /// The seconds at which rules fired, with one value for each second.
    fn fired(rules: &mut Rules, values: impl IntoIterator<Item = Option<f64>>) -> Vec<usize> {
        let mut times = Vec::new();
        for (second, value) in values.into_iter().enumerate() {
            let reading = Reading {
                elapsed: second as f64,
                interval: SECOND,
                machine: &|_| value,
                processes: None,
                logical_processors: 4,
            };
            if !rules.observe(&reading).is_empty() {
                times.push(second);
            }
        }
        times
    }

    fn values(parts: &[(usize, f64)]) -> Vec<Option<f64>> {
        let parts = parts.iter();
        parts
            .flat_map(|(count, value)| std::iter::repeat_n(Some(*value), *count))
            .collect()
    }

    fn process(name: &str, cpu: f32, hung: bool) -> ProcessSample {
        ProcessSample {
            name: name.into(),
            hung: Some(hung),
            usage: Usage {
                cpu: Some(cpu),
                memory: Some(3 << 20),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn observe(rules: &mut Rules, second: u32, processes: Option<&[ProcessSample]>) -> Vec<Fired> {
        rules.observe(&Reading {
            elapsed: second.into(),
            interval: SECOND,
            machine: &|_| None,
            processes,
            logical_processors: 4,
        })
    }

    #[test]
    fn a_rule_fires_after_its_duration_and_not_before() {
        let new = || Rules::new(&[rule(Metric::Cpu, 90.0, 10)], Duration::ZERO);
        assert_eq!(fired(&mut new(), values(&[(9, 95.0), (5, 0.0)])), [0; 0]);
        assert_eq!(fired(&mut new(), values(&[(3, 0.0), (30, 95.0)])), [12]);
        assert_eq!(fired(&mut new(), values(&[(30, 90.0)])), [0; 0], "at limit");
    }

    #[test]
    fn a_missing_reading_starts_the_duration_again() {
        let mut readings = values(&[(20, 95.0)]);
        readings[5] = None;
        let mut rules = Rules::new(&[rule(Metric::Cpu, 90.0, 10)], Duration::ZERO);
        assert_eq!(fired(&mut rules, readings), [15]);
        let mut rules = Rules::new(&[rule(Metric::Cpu, 90.0, 10)], Duration::ZERO);
        assert_eq!(
            fired(&mut rules, values(&[(8, 95.0), (4, f64::NAN), (4, 95.0)])),
            [0; 0]
        );
    }

    #[test]
    fn it_fires_again_only_after_falling_clearly_and_cooling_down() {
        let hovering = values(&[(3, 95.0), (20, 88.0), (9, 95.0)]);
        let mut rules = Rules::new(&[rule(Metric::Cpu, 90.0, 3)], Duration::ZERO);
        assert_eq!(fired(&mut rules, hovering), [2]);
        let falling = values(&[(3, 95.0), (3, 10.0), (60, 95.0)]);
        let mut rules = Rules::new(&[rule(Metric::Cpu, 90.0, 3)], Duration::ZERO);
        assert_eq!(fired(&mut rules, falling.clone()), [2, 8]);
        let mut rules = Rules::new(&[rule(Metric::Cpu, 90.0, 3)], Duration::from_secs(30));
        assert_eq!(fired(&mut rules, falling), [2, 32]);
    }

    #[test]
    fn free_space_fires_below_its_limit() {
        let space = values(&[(5, 11.0), (4, 9.0), (3, 8.0), (9, 10.5), (9, 9.0)]);
        let mut rules = Rules::new(&[rule(Metric::DiskSpace, 10.0, 3)], Duration::ZERO);
        assert_eq!(fired(&mut rules, space), [7]);
    }

    #[test]
    fn any_program_can_break_a_rule_on_its_own() {
        let mut rules = Rules::new(&[rule(Metric::AnyProgram, 90.0, 2)], Duration::ZERO);
        // Two processes of one program with 15% of four processors each.
        let busy = [
            process("a", 15.0, false),
            process("b", 1.0, false),
            process("a", 15.0, false),
        ];
        assert!(observe(&mut rules, 0, Some(&busy)).is_empty());
        let done = observe(&mut rules, 1, Some(&busy));
        assert_eq!(done.len(), 1);
        assert_eq!(
            (done[0].program.as_deref(), done[0].peak),
            (Some("a"), 120.0)
        );
        assert_eq!(rules.states[0].programs.len(), 1);
        assert!(observe(&mut rules, 2, None).is_empty());
        assert_eq!(rules.states[0].programs.len(), 1, "a gap ends nothing");
        observe(&mut rules, 3, Some(&[process("b", 1.0, false)]));
        assert!(rules.states[0].programs.is_empty());
    }

    #[test]
    fn a_window_that_hangs_is_reported_once() {
        let mut rules = Rules::new(&[rule(Metric::NotResponding, 1.0, 3)], Duration::ZERO);
        let fired = (0..20)
            .filter(|second| {
                !observe(&mut rules, *second, Some(&[process("a", 0.0, true)])).is_empty()
            })
            .collect::<Vec<_>>();
        assert_eq!(fired, [2]);
    }

    #[test]
    fn an_exit_needs_a_program_that_ran_and_stays_away() {
        let exit = Rule {
            program: "Backup.exe".into(),
            ..rule(Metric::ProgramExit, 1.0, 3)
        };
        let mut rules = Rules::new(&[exit], Duration::ZERO);
        let (with, without) = ([process("backup", 0.0, false)], [process("x", 0.0, false)]);
        let mut times = Vec::new();
        for second in 0..40 {
            let processes = match second {
                0..10 | 12..14 | 20..22 => Some(&without[..]),
                25 => None,
                24..30 => Some(&without[..]),
                30.. => Some(&without[..]),
                _ => Some(&with[..]),
            };
            if !observe(&mut rules, second, processes).is_empty() {
                times.push(second);
            }
        }
        // Not before it was seen, not for short restarts, and a missing list starts the time again.
        assert_eq!(times, [28]);
    }

    #[test]
    fn programs_have_their_own_limits() {
        let memory = Rule {
            program: "A".into(),
            ..rule(Metric::ProgramMemory, 2.0, 1)
        };
        let mut rules = Rules::new(&[memory], Duration::ZERO);
        let fired = observe(&mut rules, 0, Some(&[process("a.exe", 0.0, false)]));
        assert_eq!(fired[0].peak, 3.0);
    }

    #[test]
    fn rules_from_a_file_are_made_safe() {
        let program = |name: &str| Rule {
            program: name.into(),
            ..rule(Metric::ProgramCpu, 50.0, 5)
        };
        let mut rules = vec![
            rule(Metric::Gpu, f64::NAN, 0),
            rule(Metric::Cpu, 1e9, 9_999),
            program("  "),
            program("chrome.exe"),
            program("Chrome"),
        ];
        rules.extend((0..20).map(|n| program(&format!("p{n}"))));
        let sane = Rule::sanitize(&rules);
        assert_eq!((sane[0].limit, sane[0].seconds), (100.0, 300));
        let gpu = sane.iter().find(|rule| rule.metric == Metric::Gpu).unwrap();
        assert_eq!((gpu.limit, gpu.seconds), (95.0, 1));
        let programs = sane.iter().filter(|rule| rule.metric.is_program());
        assert_eq!(programs.count(), MAX_PROGRAMS);
        assert_eq!(Rule::sanitize(&sane), sane);
        assert_eq!(Rule::sanitize(&[]), Rule::defaults());
    }
}
