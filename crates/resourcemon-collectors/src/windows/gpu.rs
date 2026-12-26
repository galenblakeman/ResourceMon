//! GPU adapters from DXGI, matched with the load that performance counters report for each.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use resourcemon_core::GpuSample;

/// Identifies an adapter until restart.
type Luid = (u32, u32);

/// How samples name an adapter.
pub fn id(luid: windows::Win32::Foundation::LUID) -> String {
    format!("{:08x}-{:08x}", luid.HighPart as u32, luid.LowPart)
}

/// Counter values for one pass, added up per adapter.
#[derive(Default)]
pub struct Loads {
    /// Each engine's load, summed over the processes using it.
    engines: HashMap<(Luid, u32, u32), f64>,
    /// Those of them that draw.
    graphics: HashSet<(Luid, u32, u32)>,
    memory: HashMap<Luid, f64>,
    shared: HashMap<Luid, f64>,
    /// Each process's busiest engine.
    processes: HashMap<u32, f64>,
    process_memory: HashMap<u32, f64>,
}

impl Loads {
    /// Adds one instance such as `pid_4_luid_0x00000000_0x0000E6F1_phys_0_eng_1_engtype_3D`.
    pub fn add_engine(&mut self, instance: &str, percent: f64) {
        if let Some(luid) = luid(instance)
            && let Some(adapter) = number(instance, "_phys_")
            && let Some(engine) = number(instance, "_eng_")
        {
            let engine = (luid, adapter, engine);
            *self.engines.entry(engine).or_default() += percent;
            if instance.ends_with("_engtype_3D") {
                self.graphics.insert(engine);
            }
        }
        if let Some(pid) = pid(instance) {
            let busiest = self.processes.entry(pid).or_default();
            *busiest = busiest.max(percent);
        }
    }

    /// Adds one instance such as `pid_4_luid_0x00000000_0x0000E6F1_phys_0`.
    pub fn add_process_memory(&mut self, instance: &str, bytes: f64) {
        if let Some(pid) = pid(instance) {
            *self.process_memory.entry(pid).or_default() += bytes;
        }
    }

    /// Windows lists only processes that use a GPU, so one that is missing uses none, as long as any are listed.
    pub fn process_usage(&self, pid: u32) -> Option<f32> {
        let usage = self.processes.get(&pid).copied().unwrap_or(0.0);
        (!self.processes.is_empty()).then(|| usage.clamp(0.0, 100.0) as f32)
    }

    pub fn process_memory(&self, pid: u32) -> Option<u64> {
        let bytes = self.process_memory.get(&pid).copied().unwrap_or(0.0);
        (!self.process_memory.is_empty()).then_some(bytes as u64)
    }

    /// Adds one instance such as `luid_0x00000000_0x0000E6F1_phys_0`.
    pub fn add_memory(&mut self, instance: &str, bytes: f64) {
        if let Some(luid) = luid(instance) {
            *self.memory.entry(luid).or_default() += bytes;
        }
    }

    /// The same for the memory of the computer that an adapter uses.
    pub fn add_shared(&mut self, instance: &str, bytes: f64) {
        if let Some(luid) = luid(instance) {
            *self.shared.entry(luid).or_default() += bytes;
        }
    }

    /// The part and the number of the busiest engine that draws. Its clock is the one that people mean.
    fn graphics(&self, adapter: Luid) -> Option<(u32, u32)> {
        let engines = self.graphics.iter().filter(|(luid, ..)| *luid == adapter);
        let load = |engine| self.engines.get(engine).copied().unwrap_or(0.0);
        engines
            .max_by(|a, b| load(a).total_cmp(&load(b)).then_with(|| b.cmp(a)))
            .map(|(_, part, engine)| (*part, *engine))
    }

    /// The busiest engine, as Task Manager shows. Engines run in parallel, so adding them could pass 100%.
    ///
    /// Windows lists only engines that a process has open. An adapter it counts memory for but no engine is idle,
    /// as long as engines are being reported at all.
    fn usage(&self, adapter: Luid) -> Option<f32> {
        self.engines
            .iter()
            .filter(|((luid, ..), _)| *luid == adapter)
            .map(|(_, percent)| percent.clamp(0.0, 100.0) as f32)
            .reduce(f32::max)
            .or_else(|| {
                let idle = !self.engines.is_empty() && self.memory.contains_key(&adapter);
                idle.then_some(0.0)
            })
    }
}

fn luid(instance: &str) -> Option<Luid> {
    let (_, rest) = instance.split_once("luid_0x")?;
    let (high, rest) = rest.split_once("_0x")?;
    let low = rest.split('_').next()?;
    Some((
        u32::from_str_radix(high, 16).ok()?,
        u32::from_str_radix(low, 16).ok()?,
    ))
}

fn pid(instance: &str) -> Option<u32> {
    let (pid, _) = instance.strip_prefix("pid_")?.split_once('_')?;
    pid.parse().ok()
}

fn number(instance: &str, label: &str) -> Option<u32> {
    let (_, rest) = instance.split_once(label)?;
    rest.split('_').next()?.parse().ok()
}

struct Adapter {
    luid: Luid,
    id: Arc<str>,
    name: Arc<str>,
    memory: Option<u64>,
    sensors: Option<sensors::Sensors>,
}

/// The hardware adapters, listed again when Windows says they changed.
#[derive(Default)]
pub struct Adapters {
    dxgi: dxgi::Factory,
    adapters: Vec<Adapter>,
}

impl Adapters {
    pub fn samples(&mut self, loads: &Loads) -> Vec<GpuSample> {
        if let Some(adapters) = self.dxgi.changed_adapters() {
            self.adapters = adapters;
        }
        self.adapters
            .iter()
            .map(|adapter| {
                let sensors = adapter.sensors.as_ref();
                let now = sensors.map(|one| one.read()).unwrap_or_default();
                GpuSample {
                    id: adapter.id.clone(),
                    name: adapter.name.clone(),
                    usage: loads.usage(adapter.luid),
                    memory_used: loads.memory.get(&adapter.luid).map(|bytes| *bytes as u64),
                    memory_total: adapter.memory,
                    memory_shared: loads.shared.get(&adapter.luid).map(|bytes| *bytes as u64),
                    temperature: now.temperature,
                    fan_rpm: now.fan_rpm,
                    power_percent: now.power_percent,
                    power: None,
                    clock_mhz: sensors
                        .zip(loads.graphics(adapter.luid))
                        .and_then(|(one, engine)| one.clock_mhz(engine)),
                    warning: sensors.and_then(|one| one.warning),
                    maximum: sensors.and_then(|one| one.maximum),
                }
            })
            .collect()
    }
}

/// What Task Manager shows about an adapter's hardware. Needs a driver for Windows 10 1809 or later.
#[allow(unsafe_code)]
mod sensors {
    use windows::{
        Wdk::Graphics::Direct3D::{
            D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTER_PERFDATACAPS, D3DKMT_CLOSEADAPTER,
            D3DKMT_NODE_PERFDATA, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
            D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
            KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_ADAPTERPERFDATA_CAPS, KMTQAITYPE_NODEPERFDATA,
            KMTQUERYADAPTERINFOTYPE,
        },
        Win32::Foundation::LUID,
    };

    pub struct Sensors {
        adapter: u32,
        has_fan: bool,
        /// Temperatures that the driver names.
        pub warning: Option<f32>,
        pub maximum: Option<f32>,
    }

    #[derive(Default)]
    pub struct Now {
        pub temperature: Option<f32>,
        pub fan_rpm: Option<u32>,
        pub power_percent: Option<f32>,
    }

    /// From tenths of a degree. Adapters that do not know say zero.
    fn celsius(tenths: u32) -> Option<f32> {
        let celsius = tenths as f32 / 10.0;
        (0.0 < celsius && celsius < 150.0).then_some(celsius)
    }

    impl Drop for Sensors {
        fn drop(&mut self) {
            let close = D3DKMT_CLOSEADAPTER {
                hAdapter: self.adapter,
            };
            // SAFETY: the handle came from `open` and is closed only here.
            let _ = unsafe { D3DKMTCloseAdapter(&close) };
        }
    }

    impl Sensors {
        pub fn open(luid: LUID) -> Option<Self> {
            let mut open = D3DKMT_OPENADAPTERFROMLUID {
                AdapterLuid: luid,
                hAdapter: 0,
            };
            // SAFETY: the structure outlives the call.
            unsafe { D3DKMTOpenAdapterFromLuid(&mut open) }.ok().ok()?;
            let mut sensors = Self {
                adapter: open.hAdapter,
                has_fan: false,
                warning: None,
                maximum: None,
            };
            let mut limits = D3DKMT_ADAPTER_PERFDATACAPS::default();
            // SAFETY: this is the structure for this question.
            let known = unsafe { sensors.ask(KMTQAITYPE_ADAPTERPERFDATA_CAPS, &mut limits) };
            if known {
                sensors.has_fan = limits.MaxFanRPM > 0;
                sensors.warning = celsius(limits.TemperatureWarning);
                sensors.maximum = celsius(limits.TemperatureMax);
            }
            Some(sensors)
        }

        pub fn read(&self) -> Now {
            let mut data = D3DKMT_ADAPTER_PERFDATA::default();
            // SAFETY: this is the structure for this question.
            if !unsafe { self.ask(KMTQAITYPE_ADAPTERPERFDATA, &mut data) } {
                return Now::default();
            }
            // Tenths of a percent. Adapters that do not know say zero.
            let power = data.Power as f32 / 10.0;
            Now {
                temperature: celsius(data.Temperature),
                fan_rpm: self.has_fan.then_some(data.FanRPM),
                power_percent: (0.0 < power && power <= 1_000.0).then_some(power),
            }
        }

        /// The clock of one engine, given as the part of the adapter and its number there.
        pub fn clock_mhz(&self, (part, engine): (u32, u32)) -> Option<f64> {
            let mut data = D3DKMT_NODE_PERFDATA {
                NodeOrdinal: engine,
                PhysicalAdapterIndex: part,
                ..Default::default()
            };
            // SAFETY: this is the structure for this question.
            let known = unsafe { self.ask(KMTQAITYPE_NODEPERFDATA, &mut data) };
            // Drivers that do not know say zero.
            let hertz = data.Frequency;
            (known && (1..=1_000_000_000_000).contains(&hertz)).then_some(hertz as f64 / 1e6)
        }

        /// # Safety
        /// `T` must be the structure that Windows fills for this question.
        unsafe fn ask<T>(&self, question: KMTQUERYADAPTERINFOTYPE, answer: &mut T) -> bool {
            let mut query = D3DKMT_QUERYADAPTERINFO {
                hAdapter: self.adapter,
                Type: question,
                pPrivateDriverData: (&raw mut *answer).cast(),
                PrivateDriverDataSize: size_of::<T>() as u32,
            };
            // SAFETY: the pointer and the size describe `answer`, which outlives the call and fits the question.
            unsafe { D3DKMTQueryAdapterInfo(&mut query) }.is_ok()
        }
    }
}

#[allow(unsafe_code)]
mod dxgi {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
    };

    use super::{Adapter, id};

    #[derive(Default)]
    pub struct Factory(Option<IDXGIFactory1>);

    impl Factory {
        /// Lists the adapters the first time and after a change; otherwise `None`.
        pub fn changed_adapters(&mut self) -> Option<Vec<Adapter>> {
            if let Some(factory) = &self.0 {
                // SAFETY: a COM call on a factory this struct owns.
                let current = unsafe { factory.IsCurrent() };
                if current.as_bool() {
                    return None;
                }
            }
            // SAFETY: has no preconditions; the interface type fixes the returned pointer's type.
            let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }
                .inspect_err(|error| tracing::warn!("GPU list unavailable: {error}"))
                .ok()?;
            let adapters = (0..)
                // SAFETY: a COM call on an owned factory. An index past the last adapter returns an error.
                .map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok())
                // SAFETY: a COM call on an adapter this closure owns.
                .filter_map(|adapter| unsafe { adapter.GetDesc1() }.ok())
                .filter(|adapter| adapter.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
                .map(|adapter| {
                    let luid = (
                        adapter.AdapterLuid.HighPart as u32,
                        adapter.AdapterLuid.LowPart,
                    );
                    let name = String::from_utf16_lossy(&adapter.Description);
                    let sensors = super::sensors::Sensors::open(adapter.AdapterLuid);
                    Adapter {
                        luid,
                        id: id(adapter.AdapterLuid).into(),
                        name: name.trim_end_matches('\0').trim().into(),
                        sensors,
                        memory: Some(adapter.DedicatedVideoMemory as u64)
                            .filter(|bytes| *bytes > 0),
                    }
                })
                .collect();
            self.0 = Some(factory);
            Some(adapters)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPU: Luid = (0, 0xE6F1);

    #[test]
    fn an_idle_adapter_differs_from_an_unsupported_one() {
        let mut loads = Loads::default();
        loads.add_memory("luid_0x00000000_0x0000E6F1_phys_0", 0.0);
        assert_eq!(loads.usage(GPU), None, "no engine is reported at all");
        loads.add_engine(
            "pid_4_luid_0x00000000_0x00000001_phys_0_eng_0_engtype_3D",
            5.0,
        );
        assert_eq!(loads.usage(GPU), Some(0.0));
        assert_eq!(loads.usage((0, 2)), None, "no counter knows this adapter");
    }

    #[test]
    fn the_clock_is_that_of_the_busiest_engine_that_draws() {
        let mut loads = Loads::default();
        assert_eq!(loads.graphics(GPU), None);
        for (engine, kind, percent) in [(0, "3D", 1.0), (4, "3D", 9.0), (5, "Copy", 50.0)] {
            let name = "pid_4_luid_0x00000000_0x0000E6F1_phys_0_eng";
            loads.add_engine(&format!("{name}_{engine}_engtype_{kind}"), percent);
        }
        assert_eq!(loads.graphics(GPU), Some((0, 4)));
        assert_eq!(loads.graphics((0, 2)), None);
    }

    #[test]
    fn usage_is_the_busiest_engine_summed_over_processes() {
        assert_eq!(Loads::default().process_usage(4), None);
        let mut loads = Loads::default();
        loads.add_engine(
            "pid_4_luid_0x00000000_0x0000E6F1_phys_0_eng_0_engtype_3D",
            30.0,
        );
        loads.add_engine(
            "pid_8_luid_0x00000000_0x0000E6F1_phys_0_eng_0_engtype_3D",
            25.0,
        );
        loads.add_engine(
            "pid_8_luid_0x00000000_0x0000E6F1_phys_0_eng_3_engtype_Copy",
            50.0,
        );
        loads.add_engine(
            "pid_8_luid_0x00000000_0x0000AAAA_phys_0_eng_0_engtype_3D",
            99.0,
        );
        assert_eq!(loads.usage(GPU), Some(55.0));
        // A process has its own busiest engine, and one without engines is idle.
        let process = |pid| loads.process_usage(pid);
        assert_eq!(
            [process(4), process(8), process(9)],
            [30.0, 99.0, 0.0].map(Some)
        );
        assert_eq!(
            loads.process_memory(4),
            None,
            "no memory is reported at all"
        );
        loads.add_process_memory("pid_4_luid_0x00000000_0x0000E6F1_phys_0", 7.0);
        assert_eq!(loads.process_memory(4), Some(7));
    }

    #[test]
    fn idle_and_unreported_adapters_differ() {
        let mut loads = Loads::default();
        assert_eq!(loads.usage(GPU), None);
        loads.add_engine(
            "pid_4_luid_0x00000000_0x0000E6F1_phys_0_eng_0_engtype_3D",
            0.0,
        );
        assert_eq!(loads.usage(GPU), Some(0.0));
    }

    #[test]
    fn load_is_capped_and_malformed_names_are_ignored() {
        let mut loads = Loads::default();
        for name in [
            "",
            "luid_0x",
            "pid_4_luid_0xZZ_0x1_phys_0_eng_0",
            "pid_4_luid_0x00000000_0x0000E6F1_phys_0",
            "pid_4_luid_0x1FFFFFFFF_0x0_phys_0_eng_0",
        ] {
            loads.add_engine(name, 10.0);
        }
        assert!(loads.engines.is_empty());
        loads.add_engine(
            "pid_4_luid_0x00000000_0x0000E6F1_phys_0_eng_0_engtype_3D",
            180.0,
        );
        assert_eq!(loads.usage(GPU), Some(100.0));
    }
}
