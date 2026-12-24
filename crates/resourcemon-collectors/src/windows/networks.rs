//! Interface counters.
//!
//! `sysinfo` reads the same table but also looks up every interface's addresses, which took ten times as long.
#![allow(unsafe_code)]

use std::ptr;

use windows::Win32::NetworkManagement::{
    IpHelper::{
        FreeMibTable, GetIfTable2, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_ROW2,
        MIB_IF_TABLE2,
    },
    Ndis::IfOperStatusUp,
};

use crate::InterfaceCounters;

/// Marks the filter drivers layered on an adapter, each of which repeats its traffic.
const FILTER_INTERFACE: u8 = 0b10;

/// The adapters and tunnels that are up.
pub fn read() -> Vec<InterfaceCounters> {
    let mut table: *mut MIB_IF_TABLE2 = ptr::null_mut();
    // SAFETY: `table` outlives the call, which points it at a table that is freed below.
    let status = unsafe { GetIfTable2(&mut table) };
    if status.is_err() || table.is_null() {
        tracing::warn!("network interfaces unavailable: {:#x}", status.0);
        return Vec::new();
    }
    // SAFETY: on success the table holds `NumEntries` initialized rows, starting at `Table`. The pointer to them
    // is taken from the whole table, because the declared array has a length of one.
    let rows = unsafe {
        let first = ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>();
        std::slice::from_raw_parts(first, (*table).NumEntries as usize)
    };
    let interfaces = rows.iter().filter(|row| is_shown(row)).map(counters);
    let interfaces = interfaces.collect();
    // SAFETY: Windows allocated the table, `rows` is not used again, and nothing kept refers to it.
    unsafe { FreeMibTable(table.cast()) };
    interfaces
}

fn is_shown(row: &MIB_IF_ROW2) -> bool {
    row.OperStatus == IfOperStatusUp
        && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
        && row.InterfaceAndOperStatusFlags._bitfield & FILTER_INTERFACE == 0
        // Virtual switch ports and WAN miniports call themselves Ethernet but have no address.
        && (row.Type != IF_TYPE_ETHERNET_CSMACD || row.PhysicalAddressLength > 0)
}

fn counters(row: &MIB_IF_ROW2) -> InterfaceCounters {
    let length = row.Alias.iter().position(|unit| *unit == 0);
    let name = &row.Alias[..length.unwrap_or(row.Alias.len())];
    InterfaceCounters {
        name: String::from_utf16_lossy(name),
        received: row.InOctets,
        transmitted: row.OutOctets,
        link_bits_per_second: Some(row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed))
            // Windows reports an unknown speed as either of these.
            .filter(|speed| *speed != 0 && *speed != u64::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_only_adapters_and_tunnels_that_are_up() {
        let mut row = MIB_IF_ROW2 {
            OperStatus: IfOperStatusUp,
            ..Default::default()
        };
        assert!(is_shown(&row));
        row.InterfaceAndOperStatusFlags._bitfield = FILTER_INTERFACE;
        assert!(!is_shown(&row));
        row.InterfaceAndOperStatusFlags._bitfield = 0b101;
        assert!(is_shown(&row));
        row.Type = IF_TYPE_ETHERNET_CSMACD;
        assert!(!is_shown(&row));
        row.PhysicalAddressLength = 6;
        assert!(is_shown(&row));
        row.Type = IF_TYPE_SOFTWARE_LOOPBACK;
        assert!(!is_shown(&row));
        assert!(!is_shown(&MIB_IF_ROW2::default()));
    }

    #[test]
    fn reads_names_without_padding_and_unknown_speeds_as_missing() {
        let mut row = MIB_IF_ROW2::default();
        row.Alias[..2].copy_from_slice(&[u16::from(b'e'), u16::from(b'0')]);
        row.ReceiveLinkSpeed = u64::MAX;
        assert_eq!(counters(&row).name, "e0");
        assert_eq!(counters(&row).link_bits_per_second, None);
        row.Alias.fill(u16::from(b'x'));
        assert_eq!(counters(&row).name.len(), row.Alias.len());
    }

    #[test]
    fn repeated_reads_find_named_interfaces() {
        for _ in 0..3 {
            assert!(read().iter().all(|interface| !interface.name.is_empty()));
        }
    }
}
