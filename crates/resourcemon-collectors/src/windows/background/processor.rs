//! The processor's temperature and power, through the PawnIO driver if someone installed it.
//!
//! The two modules here can read some registers of the processor.

use std::time::{Duration, Instant};

use windows::core::{PCWSTR, s, w};

use super::driver::{Driver, Turns};

const AMD: &[u8] = include_bytes!("modules/AMDFamily17.bin");
const INTEL: &[u8] = include_bytes!("modules/IntelMSR.bin");

/// `THM_TCON_CUR_TMP` of AMD's families 17h to 1Ah.
const AMD_TEMPERATURE: u64 = 0x0005_9800;
/// `IA32_PACKAGE_THERM_STATUS` and `MSR_TEMPERATURE_TARGET`.
const INTEL_PACKAGE: u64 = 0x1B1;
const INTEL_TARGET: u64 = 0x1A2;
/// `RAPL_PWR_UNIT` and `PKG_ENERGY_STAT` of AMD, and the same of Intel: the size of a step, and the energy used in steps.
const AMD_ENERGY: [u64; 2] = [0xC001_0299, 0xC001_029B];
const INTEL_ENERGY: [u64; 2] = [0x606, 0x611];
/// Other tools read the same registers of AMD in two steps, and agree on this name to take turns.
const TURN: PCWSTR = w!(r"Global\Access_PCI");
/// Milliseconds. Another program was seen to keep its turn for 240, every 750.
const LONGEST_TURN: u32 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Windows on ARM has neither.
#[cfg_attr(target_arch = "aarch64", expect(dead_code))]
enum Maker {
    Amd,
    Intel,
}

impl Maker {
    /// The registers with the size of a step and with the energy.
    fn energy(self) -> [u64; 2] {
        match self {
            Self::Amd => AMD_ENERGY,
            Self::Intel => INTEL_ENERGY,
        }
    }
}

pub struct Processor {
    driver: Driver,
    maker: Maker,
    turns: Turns,
    /// The energy counter, and when it was read.
    energy: Option<(u32, Instant)>,
}

impl Processor {
    /// Fails without the driver, without administrator rights, and for processors that are not known.
    pub fn open() -> Result<Self, String> {
        let maker = maker().ok_or("this processor is not known")?;
        let module = match maker {
            Maker::Amd => AMD,
            Maker::Intel => INTEL,
        };
        Ok(Self {
            driver: Driver::open(module)?,
            maker,
            turns: Turns::new(TURN)?,
            energy: None,
        })
    }

    /// Degrees Celsius.
    pub fn temperature(&self) -> Option<f32> {
        match self.maker {
            Maker::Amd => self.smn(AMD_TEMPERATURE).and_then(amd),
            Maker::Intel => intel(self.msr(INTEL_PACKAGE)?, self.msr(INTEL_TARGET)?),
        }
    }

    /// Watts of the whole package since the last time.
    pub fn power(&mut self) -> Option<f32> {
        let [unit, energy] = self.maker.energy();
        let unit = self.msr(unit)?;
        let now = (self.msr(energy)? as u32, Instant::now());
        let (before, at) = self.energy.replace(now)?;
        watts(unit, before, now.0, now.1 - at)
    }

    fn msr(&self, register: u64) -> Option<u64> {
        self.driver.ask(s!("ioctl_read_msr"), register)
    }

    fn smn(&self, register: u64) -> Option<u64> {
        let read = || self.driver.ask(s!("ioctl_read_smn"), register);
        self.turns.take(LONGEST_TURN, read)?
    }
}

/// A step is one joule halved as often as bits 8 to 12 of `unit` say. The counter begins again after 32 bits, and when
/// the computer sleeps. So nothing can be told after a long time.
fn watts(unit: u64, before: u32, now: u32, time: Duration) -> Option<f32> {
    const LONGEST: Duration = Duration::from_secs(10);
    if time > LONGEST {
        return None;
    }
    let steps = f64::from(now.wrapping_sub(before));
    let watts = steps * 0.5_f64.powi((unit >> 8 & 0x1F) as i32) / time.as_secs_f64();
    // A counter that stands still is not there.
    (0.0 < watts && watts < 5_000.0).then_some(watts as f32)
}

/// The first 11 bits are eighths of a degree. One of two flags moves the scale by 49 degrees.
fn amd(value: u64) -> Option<f32> {
    let moved = value & 0x8_0000 != 0 || value & 0x3_0000 == 0x3_0000;
    let celsius = (value >> 21 & 0x7FF) as f32 / 8.0 - if moved { 49.0 } else { 0.0 };
    (0.0 < celsius && celsius < 150.0).then_some(celsius)
}

/// Intel counts down from the temperature at which the processor slows itself.
fn intel(status: u64, target: u64) -> Option<f32> {
    let valid = status >> 31 & 1 == 1;
    let (below, limit) = ((status >> 16 & 0x7F) as f32, (target >> 16 & 0xFF) as f32);
    let celsius = limit - below;
    (valid && limit > 0.0 && 0.0 < celsius && celsius < 150.0).then_some(celsius)
}

#[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
fn maker() -> Option<Maker> {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::__cpuid;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::__cpuid;
    let first = __cpuid(0);
    let family = {
        let id = __cpuid(1).eax;
        (id >> 8 & 0xF)
            + if id >> 8 & 0xF == 0xF {
                id >> 20 & 0xFF
            } else {
                0
            }
    };
    let mut name = Vec::new();
    for part in [first.ebx, first.edx, first.ecx] {
        name.extend(part.to_le_bytes());
    }
    match &name[..] {
        b"AuthenticAMD" if (0x17..=0x1A).contains(&family) => Some(Maker::Amd),
        // Only those with a sensor for the whole package.
        b"GenuineIntel" if first.eax >= 6 && __cpuid(6).eax >> 6 & 1 == 1 => Some(Maker::Intel),
        _ => None,
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
fn maker() -> Option<Maker> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_become_degrees() {
        assert_eq!(amd(520 << 21), Some(65.0));
        assert_eq!(amd(912 << 21 | 0x8_0000), Some(65.0));
        assert_eq!(amd(912 << 21 | 0x3_0000), Some(65.0));
        assert_eq!(amd(0), None);
        assert_eq!(amd(u64::MAX), None);
        assert_eq!(intel(1 << 31 | 35 << 16, 100 << 16), Some(65.0));
        assert_eq!(intel(35 << 16, 100 << 16), None, "not valid now");
        assert_eq!(intel(1 << 31, 0), None);
    }

    #[test]
    fn energy_becomes_watts() {
        let second = Duration::from_secs(1);
        // Steps of 1/65536 of a joule.
        assert_eq!(watts(0xA_1003, 0, 65 << 16, second), Some(65.0));
        assert_eq!(
            watts(0xA_1003, u32::MAX, (65 << 16) - 1, second),
            Some(65.0)
        );
        assert_eq!(watts(0xA_1003, 7, 7, second), None);
        assert_eq!(watts(0xA_1003, 0, 1 << 16, Duration::ZERO), None);
        let sleep = Duration::from_secs(61);
        assert_eq!(watts(0xA_1003, 1 << 20, 1 << 19, sleep), None);
    }

    #[test]
    fn nothing_is_read_without_the_driver_and_the_rights() {
        // Either both are missing, or the value makes sense.
        if let Ok(mut processor) = Processor::open() {
            assert_eq!(processor.power(), None, "one reading has no power");
            assert!(processor.temperature().is_none_or(|celsius| celsius > 0.0));
        }
    }
}
