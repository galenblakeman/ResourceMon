//! What a computer is built from. Read once when someone asks, because it does not change while a program runs.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Processor {
    pub name: Option<String>,
    pub socket: Option<String>,
    pub cores: Option<u64>,
    pub logical: Option<u64>,
    /// The rated speed. It can go higher.
    pub mhz: Option<u64>,
    pub l2_bytes: Option<u64>,
    pub l3_bytes: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Board {
    pub maker: Option<String>,
    pub model: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MemoryModule {
    pub slot: Option<String>,
    pub bytes: Option<u64>,
    /// Such as DDR5.
    pub kind: Option<&'static str>,
    /// In million transfers per second, as it is sold. Windows calls it MHz.
    pub speed: Option<u64>,
    pub maker: Option<String>,
    pub part: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drive {
    pub number: Option<u64>,
    pub model: Option<String>,
    pub bytes: Option<u64>,
    /// SSD or HDD.
    pub kind: Option<&'static str>,
    /// Such as NVMe.
    pub bus: Option<&'static str>,
    /// What the drive itself says: healthy, warning or unhealthy.
    pub health: Option<&'static str>,
    /// The drive letters on it.
    pub letters: Vec<char>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Adapter {
    pub name: Option<String>,
    /// Made by software.
    pub is_virtual: Option<bool>,
    pub connected: Option<bool>,
    pub bits_per_second: Option<u64>,
}

/// `None` where the system does not tell. Serial numbers and names that a user gave are never read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hardware {
    pub processors: Option<Vec<Processor>>,
    pub boards: Option<Vec<Board>>,
    pub modules: Option<Vec<MemoryModule>>,
    pub memory_slots: Option<u64>,
    pub drives: Option<Vec<Drive>>,
    pub adapters: Option<Vec<Adapter>>,
}
