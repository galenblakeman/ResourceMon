// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at http://mozilla.org/MPL/2.0/.
//
// The registers, the identification and the names are adapted from adaa-superio, `src/nct.rs` and `src/boards.rs`
// (https://github.com/triple112/adaa-superio), which took them from LibreHardwareMonitor (Copyright (C)
// LibreHardwareMonitor and Contributors; Partial Copyright (C) Michael Möller and Contributors). The names of the fans on
// newer boards and the places of the voltages are from LibreHardwareMonitor 0.9.6 itself, and so is what is here about
// NCT6779 and NCT679x, from its `LpcIO.cs` and `Nct677X.cs` of December 2026.

//! Fans, temperatures and voltages that the main board's monitoring chip measures, through the PawnIO driver.
//!
//! Only chips of Nuvoton: NCT668x, which most boards of MSI have, and NCT6779 and NCT679x, as on many boards of ASUS and
//! ASRock. The second kind was never tried on a real board. Nothing is set: the only writes choose what to read next.

use std::time::Duration;

use resourcemon_core::{BoardSensor, BoardSensorKind};
use windows::core::{PCWSTR, s, w};
use windows_registry::LOCAL_MACHINE;

use super::driver::{Driver, Turns};

const MODULE: &[u8] = include_bytes!("modules/LpcIO.bin");
/// Monitoring tools agree on this name to take turns with the chip.
const TURN: PCWSTR = w!(r"Global\Access_ISABUS.HTP.Method");
/// Where a chip answers questions about itself, one for each of the two places it can be.
const PLACES: [u16; 2] = [0x2E, 0x4E];
/// The part of the chip that monitors, among those that share its settings.
const MONITOR: u64 = 0x0B;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chip {
    Nct6683,
    Nct6686,
    Nct6687,
    /// The one on newer boards, which has fewer sensors and other places for the fans.
    Nct6687R,
    /// NCT6779 and all of NCT679x, which differ in how many fans they count.
    Nct679x {
        fans: usize,
    },
}

impl Chip {
    fn identify(id: u8, revision: u8, board: &str) -> Option<Self> {
        let newer = ["B840", "B850", "B860", "X870", "Z890"];
        match (id, revision) {
            (0xC7, 0x32) => Some(Self::Nct6683),
            (0xD4, 0x40 | 0x41) => Some(Self::Nct6686),
            // Both say the same about themselves.
            (0xD5, 0x92) if newer.iter().any(|name| board.contains(name)) => Some(Self::Nct6687R),
            (0xD5, 0x92) => Some(Self::Nct6687),
            (0xC5, 0x60..=0x6F) => Some(Self::Nct679x { fans: 5 }),
            (0xC8, 0x03) | (0xC9, 0x11 | 0x13) | (0xD1, 0x21) | (0xD3, 0x52) | (0xD4, 0x23) => {
                Some(Self::Nct679x { fans: 6 })
            }
            // The second chip of this board says the same, but has its sensors elsewhere.
            (0xD4, 0x2A) if board.contains("X870E NOVA") => None,
            (0xD4, 0x2A | 0x2B | 0x51) | (0xD8, 0x02 | 0x06) => Some(Self::Nct679x { fans: 7 }),
            _ => None,
        }
    }
}

/// The ports of the computer that the module lets us reach.
trait Ports {
    fn read(&self, port: u16) -> Option<u8>;
    fn write(&self, port: u16, value: u8) -> Option<()>;
}

impl Ports for Driver {
    fn read(&self, port: u16) -> Option<u8> {
        self.ask(s!("ioctl_pio_inb"), port.into())
            .map(|value| value as u8)
    }

    fn write(&self, port: u16, value: u8) -> Option<()> {
        self.run(s!("ioctl_pio_outb"), &[port.into(), value.into()])
    }
}

pub struct Board {
    driver: Driver,
    turns: Turns,
    chip: Chip,
    base: u16,
    msi: bool,
    /// The fans that turned since the start. The chip cannot tell a fan that stands still from one that is not there.
    turned: u32,
}

impl Board {
    /// Fails without the driver, without administrator rights, and for boards with another chip.
    pub fn open() -> Result<Self, String> {
        let turns = Turns::new(TURN)?;
        let about = |name| {
            let key = LOCAL_MACHINE.open(r"HARDWARE\DESCRIPTION\System\BIOS");
            key.and_then(|key| key.get_string(name)).unwrap_or_default()
        };
        let product = about("BaseBoardProduct").to_uppercase();
        for (slot, place) in PLACES.into_iter().enumerate() {
            let driver = Driver::open(MODULE)?;
            let found = turns.take(1_000, || {
                let (chip, base) = find(&driver, slot as u64, place, &product)?;
                let answers = !matches!(chip, Chip::Nct679x { .. }) || answers(&driver, base);
                Some((chip, base, answers))
            });
            if let Some((chip, base, answers)) = found.ok_or("another program is using the chip")? {
                if !answers {
                    return Err("the firmware of this board locked its monitoring chip".into());
                }
                return Ok(Self {
                    driver,
                    turns,
                    chip,
                    base,
                    msi: about("BaseBoardManufacturer").starts_with("Micro-Star"),
                    turned: 0,
                });
            }
        }
        Err("the monitoring chip of this board is not known".into())
    }

    /// Everything that has a sensor. Empty while the chip is busy.
    pub fn read(&mut self) -> Vec<BoardSensor> {
        let read = || {
            sensors(
                &self.driver,
                self.chip,
                self.base,
                self.msi,
                &mut self.turned,
            )
        };
        self.turns.take(100, read).flatten().unwrap_or_default()
    }
}

/// The chip in one of the places, and where its monitor answers.
fn find(driver: &Driver, slot: u64, place: u16, board: &str) -> Option<(Chip, u16)> {
    let setting = |number| driver.ask(s!("ioctl_superio_inb"), number);
    driver.run(s!("ioctl_select_slot"), &[slot])?;
    // Twice this value lets us ask, and 0xAA ends that. A chip of someone else does not answer.
    driver.write(place, 0x87)?;
    driver.write(place, 0x87)?;
    let ask = || {
        let chip = Chip::identify(setting(0x20)? as u8, setting(0x21)? as u8, board)?;
        driver.run(s!("ioctl_find_bars"), &[])?;
        driver.run(s!("ioctl_superio_outb"), &[0x07, MONITOR])?;
        let base = (setting(0x60)? << 8 | setting(0x61)?) as u16;
        (base >= 0x100 && base & 0xF007 == 0).then_some((chip, base))
    };
    let found = ask();
    driver.write(place, 0xAA)?;
    found
}

/// One byte of the monitor. The board's own firmware uses the same page register, and 0xFF there means that it is free.
fn register(ports: &impl Ports, base: u16, address: u16) -> Option<u8> {
    let (page, index, data) = (base + 4, base + 5, base + 6);
    let mut tries = 0;
    while ports.read(page)? != 0xFF {
        tries += 1;
        if tries == 20 {
            return None;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let [high, low] = address.to_be_bytes();
    ports.write(page, high)?;
    let value = ports.write(index, low).and_then(|()| ports.read(data));
    ports.write(page, 0xFF)?;
    value
}

/// The same for NCT679x, where the page is behind a register of its own.
fn paged(ports: &impl Ports, base: u16, address: u16) -> Option<u8> {
    let (index, data) = (base + 5, base + 6);
    let [page, low] = address.to_be_bytes();
    ports.write(index, 0x4E)?;
    ports.write(data, page)?;
    ports.write(index, low)?;
    ports.read(data)
}

/// Whether a NCT679x names its maker. The firmware can lock its ports, and opening them would change a setting.
fn answers(ports: &impl Ports, base: u16) -> bool {
    [0x804F, 0x004F].map(|address| paged(ports, base, address)) == [Some(0x5C), Some(0xA3)]
}

/// Two bytes each: whole degrees, and a half in the highest bit of the second.
const TEMPERATURES: u16 = 0x100;
/// Two bytes each, in 16ths of a millivolt.
const VOLTAGES: u16 = 0x120;
/// Two bytes each: turns per minute.
const FANS: [u16; 17] = [
    0x140, 0x142, 0x144, 0x146, 0x148, 0x14A, 0x14C, 0x14E, 0x150, 0x152, 0x154, 0x156, 0x158,
    0x15A, 0x15C, 0x15E, 0x852,
];
const NEWER_FANS: [u16; 16] = [
    0x140, 0x142, 0x144, 0x146, 0x148, 0x14A, 0x14C, 0x14E, 0x150, 0x152, 0x15E, 0x15C, 0x15A,
    0x158, 0x156, 0x154,
];
/// The same for NCT679x: whole degrees in one byte, for the system, the processor's socket and four connectors.
const PAGED_TEMPERATURES: [u16; 6] = [0x490, 0x491, 0x492, 0x493, 0x494, 0x495];
/// Two bytes each: how long a turn takes, in 13 bits.
const PAGED_FANS: [u16; 7] = [0x4B0, 0x4B2, 0x4B4, 0x4B6, 0x4B8, 0x4BA, 0x4CC];
/// What MSI connects to them, in this order. Boards of others get numbers.
const MSI_TEMPERATURES: [&str; 6] = [
    "CPU",
    "System",
    "VRM MOS",
    "Chipset",
    "CPU Socket",
    "PCIe x1",
];
const MSI_FANS: [&str; 8] = [
    "CPU Fan",
    "Pump Fan",
    "System Fan #1",
    "System Fan #2",
    "System Fan #3",
    "System Fan #4",
    "System Fan #5",
    "System Fan #6",
];
/// The same for `NEWER_FANS`. Those between have no name on most boards.
const MSI_NEWER_FANS: [&str; 16] = [
    "CPU Fan",
    "Pump Fan",
    "Chipset Fan",
    "EZ-Connect Fan",
    "Fan 5",
    "Fan 6",
    "Fan 7",
    "Fan 8",
    "Fan 9",
    "Fan 10",
    "System Fan #1",
    "System Fan #2",
    "System Fan #3",
    "System Fan #4",
    "System Fan #5",
    "System Fan #6",
];
/// The number of the register, how many times lower the voltage is there, and its name.
const RAILS: [(u16, f32, &str); 3] = [(0, 12.0, "+12V"), (1, 5.0, "+5V"), (8, 1.0, "+3.3V")];

/// `None` as soon as something does not answer, because waiting for each register would take seconds.
fn sensors(
    ports: &impl Ports,
    chip: Chip,
    base: u16,
    msi: bool,
    turned: &mut u32,
) -> Option<Vec<BoardSensor>> {
    if let Chip::Nct679x { fans } = chip {
        return paged_sensors(ports, base, fans, turned);
    }
    let pair = |address| {
        let high = register(ports, base, address)?;
        Some([high, register(ports, base, address + 1)?])
    };
    let named = |names: &[&str], index: usize, other: &str| match names.get(index) {
        Some(name) if msi => (*name).to_owned(),
        _ => format!("{other} {}", index + 1),
    };
    let (temperatures, fans, fan_names) = match chip {
        Chip::Nct6687R => (7, &NEWER_FANS[..], &MSI_NEWER_FANS[..]),
        _ => (11, &FANS[..], &MSI_FANS[..]),
    };
    let mut found = Vec::new();
    let mut add = |kind: BoardSensorKind, name: String, value: f32| {
        if kind.allows(value) {
            let name = name.into();
            found.push(BoardSensor { kind, name, value });
        }
    };
    for index in 0..temperatures {
        let [whole, half] = pair(TEMPERATURES + 2 * index as u16)?;
        let celsius = f32::from(whole as i8) + f32::from(half >> 7) / 2.0;
        // A place without a sensor says something above this, or below zero.
        if celsius <= 125.0 {
            let name = named(&MSI_TEMPERATURES, index, "Temperature");
            add(BoardSensorKind::Temperature, name, celsius);
        }
    }
    for (index, address) in fans.iter().enumerate() {
        let speed = match pair(*address)? {
            // How this one says that a fan stands still.
            [0xFF, 0xF8] if chip == Chip::Nct6687 => 0,
            bytes => u16::from_be_bytes(bytes),
        };
        *turned |= u32::from(speed > 0) << index;
        if *turned >> index & 1 == 1 {
            let name = named(fan_names, index, "Fan");
            add(BoardSensorKind::Fan, name, speed.into());
        }
    }
    if msi {
        for (index, times, name) in RAILS {
            let volts = f32::from(u16::from_be_bytes(pair(VOLTAGES + 2 * index)?)) / 16_000.0;
            add(BoardSensorKind::Voltage, name.into(), volts * times);
        }
    }
    Some(found)
}

/// The same for NCT679x. Boards connect them differently, so they get numbers. The voltages need the resistors of each
/// board, which are not known.
fn paged_sensors(
    ports: &impl Ports,
    base: u16,
    fans: usize,
    turned: &mut u32,
) -> Option<Vec<BoardSensor>> {
    // Locked ports say 0xFF everywhere, which would be fans that stand still. This can change after sleep.
    if !answers(ports, base) {
        return None;
    }
    let mut found = Vec::new();
    for (index, address) in PAGED_TEMPERATURES.into_iter().enumerate() {
        let kind = BoardSensorKind::Temperature;
        let value = f32::from(paged(ports, base, address)? as i8);
        // A connector without a sensor often says something above this, or below zero.
        if kind.allows(value) && value <= 125.0 {
            let name = format!("Temperature {}", index + 1).into();
            found.push(BoardSensor { kind, name, value });
        }
    }
    for (index, address) in PAGED_FANS.into_iter().take(fans).enumerate() {
        let kind = BoardSensorKind::Fan;
        let high = u16::from(paged(ports, base, address)?);
        let low = u16::from(paged(ports, base, address + 1)?);
        let value = match high << 5 | low & 0x1F {
            0x1FFF => 0.0,
            time => (1_350_000.0 / f32::from(time)).round(),
        };
        // Too short a time is no fan.
        if !kind.allows(value) {
            continue;
        }
        *turned |= u32::from(value > 0.0) << index;
        if *turned >> index & 1 == 1 {
            let name = format!("Fan {}", index + 1).into();
            found.push(BoardSensor { kind, name, value });
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const BASE: u16 = 0xA20;

    /// A chip behind its three ports.
    struct Fake {
        page: RefCell<u8>,
        index: RefCell<u8>,
        /// The first register, and what is there and after it.
        memory: Vec<(u16, Vec<u8>)>,
    }

    impl Ports for Fake {
        fn read(&self, port: u16) -> Option<u8> {
            if port == BASE + 4 {
                return Some(*self.page.borrow());
            }
            assert_eq!(port, BASE + 6);
            let address = u16::from_be_bytes([*self.page.borrow(), *self.index.borrow()]);
            let mut parts = self.memory.iter();
            let value = parts.find_map(|(first, bytes)| {
                bytes
                    .get(usize::from(address.checked_sub(*first)?))
                    .copied()
            });
            Some(value.unwrap_or(0))
        }

        fn write(&self, port: u16, value: u8) -> Option<()> {
            match port - BASE {
                4 => *self.page.borrow_mut() = value,
                5 => *self.index.borrow_mut() = value,
                _ => panic!("nothing else is ever written"),
            }
            Some(())
        }
    }

    fn fake(memory: Vec<(u16, Vec<u8>)>) -> Fake {
        Fake {
            page: RefCell::new(0xFF),
            index: RefCell::new(0),
            memory,
        }
    }

    /// A NCT679x behind its two ports.
    struct Paged {
        page: RefCell<u8>,
        index: RefCell<u8>,
        locked: bool,
        memory: Vec<(u16, u8)>,
    }

    impl Ports for Paged {
        fn read(&self, port: u16) -> Option<u8> {
            assert_eq!(port, BASE + 6);
            let address = u16::from_be_bytes([*self.page.borrow(), *self.index.borrow()]);
            let mut memory = self.memory.iter();
            let value = memory.find_map(|(place, value)| (*place == address).then_some(*value));
            Some(if self.locked {
                0xFF
            } else {
                value.unwrap_or(0)
            })
        }

        fn write(&self, port: u16, value: u8) -> Option<()> {
            match port - BASE {
                5 => *self.index.borrow_mut() = value,
                6 if *self.index.borrow() == 0x4E => *self.page.borrow_mut() = value,
                _ => panic!("nothing else is ever written"),
            }
            Some(())
        }
    }

    fn texts(sensors: &[BoardSensor]) -> Vec<String> {
        let texts = sensors.iter();
        texts
            .map(|sensor| format!("{} {:.2}", sensor.name, sensor.value))
            .collect()
    }

    #[test]
    fn registers_become_sensors() {
        let mut chip = fake(vec![
            // The second has no sensor, and the third is broken.
            (0x100, vec![61, 0x80, 0, 0, 0x7F, 0]),
            (0x120, vec![0x3F, 0x00, 0x3E, 0x80]),
            (0x140, vec![0x04, 0xD8]),
        ]);
        let mut turned = 0;
        let mut read = |chip: &Fake, msi| {
            let found = sensors(chip, Chip::Nct6687R, BASE, msi, &mut turned).unwrap();
            assert_eq!(*chip.page.borrow(), 0xFF, "it is free again");
            texts(&found)
        };
        let expected = ["CPU 61.50", "CPU Fan 1240.00", "+12V 12.10", "+5V 5.00"];
        assert_eq!(read(&chip, true)[..4], expected);
        assert_eq!(read(&chip, false), ["Temperature 1 61.50", "Fan 1 1240.00"]);
        chip.memory.pop();
        assert_eq!(read(&chip, true)[1], "CPU Fan 0.00", "it turned before");
    }

    /// What the chip of a PRO X870E-P WIFI said on 25 December 2026.
    #[test]
    fn a_real_board_reads_as_it_should() {
        let mut fans = vec![0; 32];
        fans[..2].copy_from_slice(&[0x06, 0x72]);
        fans[26..28].copy_from_slice(&[0x04, 0x91]);
        fans[30..].copy_from_slice(&[0x04, 0xD7]);
        let chip = fake(vec![
            (
                0x100,
                vec![0x3F, 0, 0x22, 0, 0x29, 0, 0x25, 0x80, 0x23, 0x80],
            ),
            (0x120, vec![0x3F, 0x00, 0x3F, 0x60]),
            (0x130, vec![0xD1, 0x80]),
            (0x140, fans),
        ]);
        let found = sensors(&chip, Chip::Nct6687R, BASE, true, &mut 0).unwrap();
        let expected = [
            "CPU 63.00",
            "System 34.00",
            "VRM MOS 41.00",
            "Chipset 37.50",
            "CPU Socket 35.50",
            "CPU Fan 1650.00",
            "System Fan #1 1239.00",
            "System Fan #3 1169.00",
            "+12V 12.10",
            "+5V 5.07",
            "+3.3V 3.35",
        ];
        assert_eq!(texts(&found), expected);
    }

    #[test]
    fn a_paged_chip_reads_until_it_is_locked() {
        let maker = [(0x804F, 0x5C), (0x004F, 0xA3)];
        // The third has no sensor, and the fourth is broken.
        let warm = [(0x490, 34), (0x491, 41), (0x492, 0xF0), (0x493, 127)];
        // 1,125 in 13 bits, then a fan that stands still, and one that the smaller chips do not have.
        let fans = [(0x4B0, 0x23), (0x4B1, 0x05), (0x4B2, 0xFF), (0x4B3, 0x1F)];
        let last = [(0x4CC, 0x23), (0x4CD, 0x05)];
        let mut chip = Paged {
            page: RefCell::new(0),
            index: RefCell::new(0),
            locked: false,
            memory: [&maker[..], &warm, &fans, &last].concat(),
        };
        let mut turned = 0;
        let mut read = |chip: &Paged, fans| {
            let found = sensors(chip, Chip::Nct679x { fans }, BASE, true, &mut turned);
            found.map(|found| texts(&found))
        };
        let expected = [
            "Temperature 1 34.00",
            "Temperature 2 41.00",
            "Fan 1 1200.00",
        ];
        assert_eq!(read(&chip, 6).unwrap(), expected);
        assert_eq!(read(&chip, 7).unwrap()[3], "Fan 7 1200.00");
        chip.memory
            .retain(|(place, _)| *place != 0x4B0 && *place != 0x4B1);
        chip.memory.extend([(0x4B0, 0xFF), (0x4B1, 0x1F)]);
        assert_eq!(read(&chip, 6).unwrap()[2], "Fan 1 0.00", "it turned before");
        chip.locked = true;
        assert_eq!(read(&chip, 6), None, "not fans that stand still");
    }

    #[test]
    fn a_busy_chip_is_left_alone() {
        let chip = fake(vec![(0x100, vec![61, 0])]);
        *chip.page.borrow_mut() = 0x01;
        assert_eq!(sensors(&chip, Chip::Nct6687, BASE, true, &mut 0), None);
        assert_eq!((*chip.page.borrow(), *chip.index.borrow()), (0x01, 0));
    }

    #[test]
    fn chips_are_told_apart() {
        let find = |id, revision, board| Chip::identify(id, revision, board);
        assert_eq!(find(0xD5, 0x92, "PRO X870E-P WIFI"), Some(Chip::Nct6687R));
        assert_eq!(find(0xD5, 0x92, "MAG B550 TOMAHAWK"), Some(Chip::Nct6687));
        assert_eq!(find(0xC5, 0x62, ""), Some(Chip::Nct679x { fans: 5 }));
        assert_eq!(find(0xD4, 0x23, ""), Some(Chip::Nct679x { fans: 6 }));
        assert_eq!(find(0xD4, 0x41, ""), Some(Chip::Nct6686));
        assert_eq!(find(0xD8, 0x02, ""), Some(Chip::Nct679x { fans: 7 }));
        assert_eq!(find(0xD4, 0x2A, "X870E NOVA WIFI"), None, "the second one");
        assert_eq!(find(0x86, 0x89, ""), None, "of another maker");
        assert_eq!(find(0xFF, 0xFF, ""), None, "nothing is there");
    }

    #[test]
    fn nothing_is_read_without_the_driver_and_the_rights() {
        // Either something is missing, or the values make sense.
        if let Ok(mut board) = Board::open() {
            let sensors = board.read();
            assert!(sensors.iter().all(|one| one.kind.allows(one.value)));
        }
    }
}
