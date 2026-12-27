//! Conditions that capture the last minutes or raise an alert.
//!
//! A rule fires once its condition held for its duration. It can fire again only after the reading fell clearly below
//! the limit for as long, so that a value around the limit does not fire over and over. A missing reading or a gap
//! starts the duration again and proves nothing.

use std::{collections::HashMap, ops::RangeInclusive, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{
    DiskSample, ProbeOutcome, ProcessSample, RUNNING, STOPPED, ServiceGroup, Usage, group,
    is_target,
};

/// Rules about a named program, service or address that one metric can have.
pub const MAX_PROGRAMS: usize = 8;

/// What a rule watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Metric {
    /// Percent of the machine, as [`Self::Memory`], [`Self::Committed`] and [`Self::Gpu`].
    Cpu,
    Memory,
    Committed,
    /// Times a second that the disk was read to bring memory back.
    Paging,
    /// Percent of the time that the volume was busy.
    Disk,
    SecondDisk,
    ThirdDisk,
    FourthDisk,
    /// Milliseconds.
    DiskResponse,
    SecondDiskResponse,
    ThirdDiskResponse,
    FourthDiskResponse,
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
    /// Megabits per second in the busier direction.
    ProgramNetwork,
    /// Holds once a program that ran is gone.
    ProgramExit,
    /// As those of programs, for a service that does not share its process.
    ServiceCpu,
    ServiceMemory,
    ServiceNetwork,
    /// Holds once a service that ran is stopped.
    ServiceStop,
    /// Milliseconds until an address answers. The duration counts answers, not seconds.
    ProbeSlow,
    /// Holds while an address does not answer, counted in the same way.
    ProbeTimeout,
    /// Free gibibytes. Holds below the limit.
    DiskSpace,
    SecondDiskSpace,
    ThirdDiskSpace,
    FourthDiskSpace,
    /// The same for whichever volume falls below the limit, shown or not.
    AnyDiskSpace,
    /// Degrees Celsius.
    CpuTemperature,
    GpuTemperature,
    DiskTemperature,
    SecondDiskTemperature,
    ThirdDiskTemperature,
    FourthDiskTemperature,
    /// Holds while the processor may not run at its full speed.
    CpuLimited,
    /// Holds while the card is as hot as its driver warns of.
    GpuHot,
}

/// What rules can watch about each of the disks that are shown, in their order.
const DISKS: [[Metric; 4]; 4] = [
    [
        Metric::Disk,
        Metric::SecondDisk,
        Metric::ThirdDisk,
        Metric::FourthDisk,
    ],
    [
        Metric::DiskResponse,
        Metric::SecondDiskResponse,
        Metric::ThirdDiskResponse,
        Metric::FourthDiskResponse,
    ],
    [
        Metric::DiskSpace,
        Metric::SecondDiskSpace,
        Metric::ThirdDiskSpace,
        Metric::FourthDiskSpace,
    ],
    [
        Metric::DiskTemperature,
        Metric::SecondDiskTemperature,
        Metric::ThirdDiskTemperature,
        Metric::FourthDiskTemperature,
    ],
];

impl Metric {
    /// The same metric of the first disk, and which disk this one is about. Others stay as they are.
    pub fn of_disk(self) -> (Self, usize) {
        let place =
            |disks: &[Self; 4]| Some((disks[0], disks.iter().position(|one| *one == self)?));
        DISKS.iter().find_map(place).unwrap_or((self, 0))
    }

    /// Whether it is about free space, whose rules hold below their limit.
    pub fn is_space(self) -> bool {
        matches!(self.of_disk().0, Self::DiskSpace | Self::AnyDiskSpace)
    }

    /// Whether its rules name something to watch. There can be several of them.
    pub fn is_named(self) -> bool {
        self.is_program() || self.is_service() || self.is_probe()
    }

    pub fn is_program(self) -> bool {
        matches!(
            self,
            Self::ProgramCpu | Self::ProgramMemory | Self::ProgramNetwork | Self::ProgramExit
        )
    }

    pub fn is_service(self) -> bool {
        matches!(
            self,
            Self::ServiceCpu | Self::ServiceMemory | Self::ServiceNetwork | Self::ServiceStop
        )
    }

    /// Whether it is about the answers of an address.
    pub fn is_probe(self) -> bool {
        matches!(self, Self::ProbeSlow | Self::ProbeTimeout)
    }

    /// Whether it means something only after what it names was seen to run.
    fn is_end(self) -> bool {
        matches!(self, Self::ProgramExit | Self::ServiceStop)
    }

    /// Whether it only notifies, because what led to it is not in the readings.
    pub fn only_alerts(self) -> bool {
        self.is_end() || self.is_space()
    }

    /// Whether it has a limit to set.
    pub fn has_limit(self) -> bool {
        !matches!(
            self,
            Self::NotResponding
                | Self::ProgramExit
                | Self::ServiceStop
                | Self::ProbeTimeout
                | Self::CpuLimited
                | Self::GpuHot
        )
    }

    /// The limits that make sense.
    pub fn limits(self) -> RangeInclusive<f64> {
        let highest = match self.of_disk().0 {
            Self::Cpu | Self::Memory | Self::Committed | Self::Disk | Self::Gpu => 100.0,
            Self::DiskResponse => 60_000.0,
            Self::Paging => 1_000_000.0,
            Self::Network | Self::ProgramNetwork | Self::ServiceNetwork => 100_000.0,
            Self::AnyProgram | Self::ProgramCpu | Self::ServiceCpu => 25_600.0,
            // After a second it counts as no answer.
            Self::ProbeSlow => 999.0,
            Self::ProgramMemory | Self::ServiceMemory | Self::DiskSpace | Self::AnyDiskSpace => {
                1_048_576.0
            }
            Self::CpuTemperature | Self::GpuTemperature | Self::DiskTemperature => 150.0,
            // Those without a limit to set.
            _ => 1.0,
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
    /// The name of a program or service, or an address, for metrics that need one.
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

    /// One rule for each metric that needs no name, in the order to show them. CPU is on, so that turning on the
    /// feature does something.
    pub fn defaults() -> Vec<Self> {
        let mut rules: Vec<Self> = [
            (Metric::Cpu, 90.0, 10),
            (Metric::Memory, 90.0, 30),
            (Metric::Committed, 90.0, 30),
            (Metric::Paging, 100.0, 30),
            (Metric::Disk, 95.0, 15),
            (Metric::SecondDisk, 95.0, 15),
            (Metric::ThirdDisk, 95.0, 15),
            (Metric::FourthDisk, 95.0, 15),
            (Metric::DiskResponse, 25.0, 10),
            (Metric::SecondDiskResponse, 25.0, 10),
            (Metric::ThirdDiskResponse, 25.0, 10),
            (Metric::FourthDiskResponse, 25.0, 10),
            (Metric::Network, 50.0, 10),
            (Metric::Gpu, 95.0, 10),
            (Metric::AnyProgram, 90.0, 30),
            (Metric::NotResponding, 1.0, 3),
            (Metric::DiskSpace, 10.0, 30),
            (Metric::SecondDiskSpace, 10.0, 30),
            (Metric::ThirdDiskSpace, 10.0, 30),
            (Metric::FourthDiskSpace, 10.0, 30),
            (Metric::AnyDiskSpace, 10.0, 30),
            (Metric::CpuTemperature, 90.0, 10),
            (Metric::GpuTemperature, 85.0, 10),
            (Metric::DiskTemperature, 70.0, 30),
            (Metric::SecondDiskTemperature, 70.0, 30),
            (Metric::ThirdDiskTemperature, 70.0, 30),
            (Metric::FourthDiskTemperature, 70.0, 30),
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
        for rule in rules.iter().filter(|rule| rule.metric.is_named()) {
            let rule = sane(rule, 90.0);
            if rule.metric.is_probe() && !is_target(&rule.program) {
                continue;
            }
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
    /// Every volume, shown or not.
    pub disks: &'a [DiskSample],
    /// `None` when they could not be read.
    pub processes: Option<&'a [ProcessSample]>,
    pub logical_processors: usize,
    /// `None` when they could not be read, or no rule needs them.
    pub services: Option<&'a [ServiceGroup]>,
}

/// A rule whose condition held for its duration.
#[derive(Debug, Clone, PartialEq)]
pub struct Fired {
    pub rule: Rule,
    /// The program that did it, or the service, address or volume that it is about.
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
    /// How many answers of its address were counted.
    answers: f64,
    /// For metrics that watch every program or volume. Holds only those that matter now.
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
            // It must be seen to run before its end means anything.
            machine: Run::new(!rule.metric.is_end()),
            rule: rule.clone(),
            fired: None,
            answers: 0.0,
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

    /// Whether a reading should have services.
    pub fn needs_services(&self) -> bool {
        self.states
            .iter()
            .any(|state| state.rule.metric.is_service())
    }

    /// Takes one answer of an address, or that there was none, and returns the rules that it completed.
    pub fn answer(&mut self, address: &str, outcome: ProbeOutcome, elapsed: f64) -> Vec<Fired> {
        let mut fired = Vec::new();
        for state in &mut self.states {
            let rule = &state.rule;
            if !rule.metric.is_probe() || !rule.program.eq_ignore_ascii_case(address) {
                continue;
            }
            let value = match (rule.metric, outcome) {
                (Metric::ProbeSlow, ProbeOutcome::Reply(milliseconds)) => Some(milliseconds),
                (Metric::ProbeTimeout, ProbeOutcome::Reply(_)) => Some(0.0),
                (Metric::ProbeTimeout, ProbeOutcome::Timeout) => Some(1.0),
                _ => None,
            };
            state.answers += 1.0;
            // Each answer stands for one second, so that the duration counts them.
            let step = Step {
                rule,
                elapsed: state.answers,
                interval: 1.0,
                cooling: state
                    .fired
                    .is_some_and(|fired| elapsed - fired < self.cooldown),
            };
            if let Some((peak, _)) = step.advance(&mut state.machine, value) {
                fired.push(Fired {
                    program: Some(rule.program.as_str().into()),
                    rule: rule.clone(),
                    peak,
                    peak_at: elapsed,
                });
                state.fired = Some(elapsed);
            }
        }
        fired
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
        let answers = |state: &&mut State| !state.rule.metric.is_probe();
        for state in self.states.iter_mut().filter(answers) {
            let processors = reading.logical_processors as f64;
            match state.rule.metric {
                Metric::AnyProgram => {
                    let values = groups.as_ref().map(|groups| {
                        let cpu = |usage: &Usage| Some(f64::from(usage.cpu?) * processors);
                        groups
                            .iter()
                            .map(move |(name, usage, _)| (*name, cpu(usage)))
                    });
                    state.watch_all(values, reading, self.cooldown, &mut fired);
                }
                Metric::NotResponding => {
                    let values = groups.as_ref().map(|groups| {
                        let groups = groups.iter();
                        groups.map(|(name, _, hung)| (*name, Some(f64::from(u8::from(*hung)))))
                    });
                    state.watch_all(values, reading, self.cooldown, &mut fired);
                }
                Metric::AnyDiskSpace => {
                    // One that is no larger than the limit would always be low.
                    let least = state.rule.limit * f64::from(1 << 30);
                    let disks = reading.disks.iter().filter(|disk| {
                        !disk.read_only && !disk.starts_system() && disk.total as f64 > least
                    });
                    // A volume without activity is not a drive, such as one that only shows files of a cloud.
                    let values = disks.map(|disk| (&disk.id, disk.read.and(disk.free_gib())));
                    state.watch_all(Some(values), reading, self.cooldown, &mut fired);
                }
                metric => {
                    let value = if metric.is_program() {
                        groups.as_ref().and_then(|groups| {
                            let mut groups = groups.iter();
                            let found =
                                groups.find(|(name, ..)| is_program(name, &state.rule.program));
                            match metric {
                                Metric::ProgramExit => Some(f64::from(u8::from(found.is_none()))),
                                metric => used(metric, &found?.1, processors),
                            }
                        })
                    } else if metric.is_service() {
                        let groups = reading.services.unwrap_or_default();
                        service(metric, &state.rule.program, groups, processors)
                    } else {
                        (reading.machine)(metric)
                    };
                    let step = Step::new(&state.rule, reading, state.fired, self.cooldown);
                    if let Some((peak, peak_at)) = step.advance(&mut state.machine, value) {
                        state.fired = Some(reading.elapsed);
                        fired.push(Fired {
                            program: metric
                                .is_named()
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

/// What a program or service uses, in the unit of the limit.
fn used(metric: Metric, usage: &Usage, processors: f64) -> Option<f64> {
    match metric {
        Metric::ProgramCpu | Metric::ServiceCpu => Some(f64::from(usage.cpu?) * processors),
        Metric::ProgramMemory | Metric::ServiceMemory => {
            Some(usage.memory? as f64 / f64::from(1 << 20))
        }
        _ => Some(usage.received?.max(usage.sent?) * 8.0 / 1e6),
    }
}

fn service(metric: Metric, name: &str, groups: &[ServiceGroup], processors: f64) -> Option<f64> {
    let is_wanted = |one: &crate::Service| one.name.eq_ignore_ascii_case(name);
    let group = groups
        .iter()
        .find(|group| group.services.iter().any(is_wanted))?;
    if metric != Metric::ServiceStop {
        // What several services use together says nothing about one of them.
        let alone = group.services.len() == 1;
        return used(metric, &group.usage, processors).filter(|_| alone);
    }
    // Anything between, such as paused, proves neither.
    match group.services.iter().find(|one| is_wanted(one))?.state {
        RUNNING => Some(0.0),
        STOPPED => Some(1.0),
        _ => None,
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
    /// Follows every program or volume that breaks the limit, or did until recently.
    fn watch_all<'a>(
        &mut self,
        values: Option<impl Iterator<Item = (&'a Arc<str>, Option<f64>)>>,
        reading: &Reading<'_>,
        cooldown: f64,
        fired: &mut Vec<Fired>,
    ) {
        let Some(values) = values else {
            // Not evidence that any of them ended.
            for run in self.programs.values_mut() {
                Step::new(&self.rule, reading, self.fired, cooldown).advance(run, None);
            }
            return;
        };
        for (name, value) in values {
            let step = Step::new(&self.rule, reading, self.fired, cooldown);
            if !self.programs.contains_key(name) {
                if step.level(value) != Level::Holds {
                    continue;
                }
                self.programs.insert(name.clone(), Run::new(true));
            }
            let Some(run) = self.programs.get_mut(name) else {
                continue;
            };
            if let Some((peak, peak_at)) = step.advance(run, value) {
                self.fired = Some(reading.elapsed);
                fired.push(Fired {
                    rule: self.rule.clone(),
                    program: Some(name.clone()),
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
            metric if metric.is_space() => (value < limit, value > limit * 1.1),
            Metric::Network | Metric::ProgramNetwork | Metric::ServiceNetwork => {
                (value >= limit, value < limit * 0.9)
            }
            // Never more than half the limit, so that a low one can be left again.
            _ => (value >= limit, value < limit - (limit / 2.0).min(5.0)),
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
                // Seeing it once proves that it runs.
                run.armed |= self.rule.metric.is_end() || long_enough(since, self.rule.seconds);
            }
            Level::Holds => {
                run.clear = None;
                let value = value.unwrap_or_default();
                let higher = if self.rule.metric.is_space() {
                    value < run.peak.0
                } else {
                    value > run.peak.0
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
                disks: &[],
                processes: None,
                logical_processors: 4,
                services: None,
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
            disks: &[],
            processes,
            logical_processors: 4,
            services: None,
        })
    }

    #[test]
    fn a_rule_fires_after_its_duration_and_not_before() {
        let new = || Rules::new(&[rule(Metric::Cpu, 90.0, 10)], Duration::ZERO);
        assert_eq!(fired(&mut new(), values(&[(9, 95.0), (5, 0.0)])), [0; 0]);
        assert_eq!(fired(&mut new(), values(&[(3, 0.0), (30, 95.0)])), [12]);
        assert_eq!(fired(&mut new(), values(&[(30, 89.9)])), [0; 0]);
        // Nothing passes 100%, so a rule with that limit would otherwise never fire.
        assert_eq!(fired(&mut new(), values(&[(30, 90.0)])), [9], "at limit");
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
    fn metrics_of_disks_know_theirs() {
        assert_eq!(Metric::ThirdDiskSpace.of_disk(), (Metric::DiskSpace, 2));
        assert_eq!(Metric::Cpu.of_disk(), (Metric::Cpu, 0));
        for metric in DISKS.into_iter().flatten() {
            let mut rules = Rule::defaults().into_iter();
            assert!(rules.any(|rule| rule.metric == metric), "{metric:?}");
        }
    }

    #[test]
    fn any_volume_can_run_out_of_space_on_its_own() {
        let disk = |id: &str, free: u64, read| DiskSample {
            id: id.into(),
            total: 100 << 30,
            available: free << 30,
            read,
            ..Default::default()
        };
        let mut rules = Rules::new(&[rule(Metric::AnyDiskSpace, 10.0, 2)], Duration::ZERO);
        let mut observe = |second: u32, disks: &[DiskSample]| {
            let fired = rules.observe(&Reading {
                elapsed: second.into(),
                interval: SECOND,
                machine: &|_| Some(0.0),
                disks,
                processes: None,
                logical_processors: 4,
                services: None,
            });
            let fired = fired.into_iter();
            let fired = fired.map(|one| (one.program.unwrap().to_string(), one.peak));
            fired.collect::<Vec<_>>()
        };
        let image = DiskSample {
            read_only: true,
            ..disk("I:", 0, Some(0.0))
        };
        let cloud = disk("J:", 9, None);
        let stick = DiskSample {
            total: 8 << 30,
            ..disk("K:", 7, Some(0.0))
        };
        let mut disks = [
            disk("C:", 50, Some(0.0)),
            disk("F:", 9, Some(0.0)),
            image,
            cloud,
            stick,
            disk("/boot/efi", 1, Some(0.0)),
        ];
        assert!(observe(0, &disks).is_empty());
        assert_eq!(observe(1, &disks), [("F:".to_owned(), 9.0)]);
        // Another one is noticed while the first is still low, and each only once.
        disks[0].available = 5 << 30;
        assert!(observe(2, &disks).is_empty());
        assert_eq!(observe(3, &disks), [("C:".to_owned(), 5.0)]);
        assert!((4..20).all(|second| observe(second, &disks).is_empty()));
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
    fn traffic_of_a_program_counts_in_the_busier_direction() {
        let network = Rule {
            program: "a".into(),
            ..rule(Metric::ProgramNetwork, 50.0, 1)
        };
        let mut rules = Rules::new(&[network], Duration::ZERO);
        let mut one = process("a.exe", 0.0, false);
        assert!(
            observe(&mut rules, 0, Some(&[one.clone()])).is_empty(),
            "unknown"
        );
        (one.usage.received, one.usage.sent) = (Some(1e6), Some(8e6));
        assert_eq!(observe(&mut rules, 1, Some(&[one]))[0].peak, 64.0);
    }

    #[test]
    fn a_service_must_have_run_and_must_be_alone_to_be_measured() {
        let about = |metric, limit, seconds| Rule {
            program: "Spooler".into(),
            ..rule(metric, limit, seconds)
        };
        let group = |names: &[&str], state| ServiceGroup {
            services: names
                .iter()
                .map(|name| crate::Service {
                    name: (*name).into(),
                    title: String::new(),
                    state,
                    pid: None,
                    start: None,
                    triggered: false,
                    stoppable: false,
                })
                .collect(),
            usage: Usage {
                memory: Some(3 << 20),
                ..Default::default()
            },
            ..Default::default()
        };
        let watch = |rules: &mut Rules, second: u32, groups: Option<&[ServiceGroup]>| {
            let reading = Reading {
                elapsed: second.into(),
                interval: SECOND,
                machine: &|_| None,
                disks: &[],
                processes: None,
                logical_processors: 4,
                services: groups,
            };
            !rules.observe(&reading).is_empty()
        };
        let mut rules = Rules::new(&[about(Metric::ServiceStop, 1.0, 2)], Duration::ZERO);
        assert!(rules.needs_services());
        let (runs, stopped) = (
            [group(&["spooler"], RUNNING)],
            [group(&["spooler"], STOPPED)],
        );
        let changing = [group(&["spooler"], "stopping")];
        let seen: [Option<&[ServiceGroup]>; 11] = [
            Some(&stopped),
            Some(&stopped),
            Some(&stopped),
            Some(&runs),
            Some(&changing),
            Some(&stopped),
            None,
            Some(&stopped),
            Some(&stopped),
            Some(&stopped),
            Some(&[]),
        ];
        let fired = (0..)
            .zip(seen)
            .filter(|(second, groups)| watch(&mut rules, *second, *groups));
        let fired: Vec<u32> = fired.map(|(second, _)| second).collect();
        assert_eq!(fired, [8], "not before it ran, and a gap starts again");

        let mut rules = Rules::new(&[about(Metric::ServiceMemory, 2.0, 1)], Duration::ZERO);
        assert!(!watch(
            &mut rules,
            0,
            Some(&[group(&["spooler", "other"], RUNNING)])
        ));
        assert!(watch(&mut rules, 1, Some(&runs)));
    }

    #[test]
    fn addresses_are_counted_in_answers() {
        use ProbeOutcome::{Reply, Timeout, Unavailable};
        let about = |metric, limit| Rule {
            program: "router".into(),
            ..rule(metric, limit, 3)
        };
        let all = [
            about(Metric::ProbeSlow, 100.0),
            about(Metric::ProbeTimeout, 1.0),
        ];
        let mut rules = Rules::new(&all, Duration::ZERO);
        let mut fired = Vec::new();
        let mut hear = |address: &str, outcomes: &[ProbeOutcome]| {
            for outcome in outcomes {
                // Far apart, as they are when several addresses take turns.
                let time = 15.0 * (fired.len() + 1) as f64;
                let found = rules.answer(address, *outcome, time);
                fired.push(found.first().map(|one| (one.rule.metric, one.peak)));
            }
            std::mem::take(&mut fired)
        };
        assert_eq!(
            hear(
                "Router",
                &[Reply(150.0), Reply(300.0), Timeout, Reply(150.0)]
            ),
            [None; 4]
        );
        assert_eq!(hear("other", &[Timeout; 5]), [None; 5]);
        let slow = Some((Metric::ProbeSlow, 200.0));
        assert_eq!(hear("router", &[Reply(200.0), Reply(120.0)]), [None, slow]);
        let gone = Some((Metric::ProbeTimeout, 1.0));
        assert_eq!(hear("router", &[Timeout, Timeout, Unavailable]), [None; 3]);
        assert_eq!(hear("router", &[Timeout; 4]), [None, None, gone, None]);
        // They are not mixed up with readings.
        assert!(observe(&mut rules, 99, Some(&[])).is_empty());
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
            Rule {
                program: "not an address".into(),
                ..rule(Metric::ProbeSlow, 50.0, 5)
            },
        ];
        rules.extend((0..20).map(|n| program(&format!("p{n}"))));
        let sane = Rule::sanitize(&rules);
        assert_eq!((sane[0].limit, sane[0].seconds), (100.0, 300));
        let gpu = sane.iter().find(|rule| rule.metric == Metric::Gpu).unwrap();
        assert_eq!((gpu.limit, gpu.seconds), (95.0, 1));
        let programs = sane.iter().filter(|rule| rule.metric.is_named());
        assert_eq!(programs.count(), MAX_PROGRAMS);
        assert_eq!(Rule::sanitize(&sane), sane);
        assert_eq!(Rule::sanitize(&[]), Rule::defaults());
    }
}
