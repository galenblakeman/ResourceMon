//! TCP connections and UDP ports with their processes, from the tables that `netstat` shows too.
#![allow(unsafe_code)]

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};

use resourcemon_core::{Connection, Connections, Protocol};
use windows::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
    },
    Networking::WinSock::{ADDRESS_FAMILY, AF_INET, AF_INET6},
};

/// More than half a million connections.
const MAX_BYTES: u32 = 32 << 20;
/// The tables grow while they are read, so the first size can be too small.
const ATTEMPTS: usize = 5;

pub fn read() -> Connections {
    let mut list = Vec::new();
    let mut complete = [true; 2];
    for (complete, family) in complete.iter_mut().zip([AF_INET, AF_INET6]) {
        for protocol in [Protocol::Tcp, Protocol::Udp] {
            match table(protocol, family) {
                Some(table) => rows(&table, protocol, family == AF_INET6, &mut list),
                None => *complete = false,
            }
        }
    }
    Connections {
        list,
        ipv4: complete[0],
        ipv6: complete[1],
        own_only: false,
    }
}

/// One table as Windows writes it: the number of rows, then the rows. All of it is numbers of 32 bits.
fn table(protocol: Protocol, family: ADDRESS_FAMILY) -> Option<Vec<u32>> {
    // Most tables fit, which saves asking for the size first.
    let mut buffer = vec![0_u32; 4 << 10];
    for _ in 0..ATTEMPTS {
        let mut size = u32::try_from(buffer.len() * 4).ok()?;
        let place = Some(buffer.as_mut_ptr().cast());
        let family = family.0.into();
        // SAFETY: `place` points to `size` writable bytes, aligned for the tables, whose fields have at most 32 bits.
        // Both live until the call returns.
        let status = unsafe {
            match protocol {
                Protocol::Tcp => {
                    GetExtendedTcpTable(place, &mut size, false, family, TCP_TABLE_OWNER_PID_ALL, 0)
                }
                Protocol::Udp => {
                    GetExtendedUdpTable(place, &mut size, false, family, UDP_TABLE_OWNER_PID, 0)
                }
            }
        };
        if status == NO_ERROR.0 {
            return Some(buffer);
        }
        if status != ERROR_INSUFFICIENT_BUFFER.0 || size > MAX_BYTES {
            tracing::warn!("connections unavailable: error {status}");
            return None;
        }
        // Room for some that begin until the next attempt.
        buffer.resize(size as usize / 4 + 1_024, 0);
    }
    None
}

fn rows(table: &[u32], protocol: Protocol, v6: bool, list: &mut Vec<Connection>) {
    let width = match (protocol, v6) {
        (Protocol::Tcp, false) => 6,
        (Protocol::Tcp, true) => 14,
        (Protocol::Udp, false) => 3,
        (Protocol::Udp, true) => 7,
    };
    let Some((count, rows)) = table.split_first() else {
        return;
    };
    list.extend(rows.chunks_exact(width).take(*count as usize).map(|row| {
        let (local, remote, state) = match (protocol, v6) {
            (Protocol::Tcp, false) => (v4(&row[1..]), Some(v4(&row[3..])), Some(row[0])),
            (Protocol::Tcp, true) => (self::v6(row), Some(self::v6(&row[6..])), Some(row[12])),
            (Protocol::Udp, false) => (v4(row), None, None),
            (Protocol::Udp, true) => (self::v6(row), None, None),
        };
        let state = state.and_then(state_name);
        Connection {
            protocol,
            local,
            // A port that listens has no other side yet.
            remote: remote.filter(|_| state != Some("listening")),
            state,
            // Zero after the process closed it and Windows still waits for late packets.
            pid: Some(row[width - 1]).filter(|pid| *pid != 0),
        }
    }));
}

/// The network's order of bytes, in the lower half.
fn port(word: u32) -> u16 {
    u16::from_be(word as u16)
}

fn v4(words: &[u32]) -> SocketAddr {
    (Ipv4Addr::from(words[0].to_ne_bytes()), port(words[1])).into()
}

/// The address, its scope and the port.
fn v6(words: &[u32]) -> SocketAddr {
    let mut address = [0; 16];
    for (bytes, word) in address.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        bytes.copy_from_slice(&word.to_ne_bytes());
    }
    SocketAddrV6::new(Ipv6Addr::from(address), port(words[5]), 0, words[4]).into()
}

fn state_name(state: u32) -> Option<&'static str> {
    const NAMES: [&str; 12] = [
        "closed",
        "listening",
        "opening",
        "answering",
        "established",
        "closing",
        "closing",
        "closed by the other side",
        "closing",
        "closing",
        "waiting after closing",
        "closed",
    ];
    NAMES.get((state as usize).checked_sub(1)?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_read_in_the_order_of_the_network() {
        let port = u32::from(8_080_u16.to_be());
        let home = u32::from_ne_bytes([127, 0, 0, 1]);
        let mut list = Vec::new();
        // The second row is beyond the count.
        let table = [1, 5, home, port, home, port, 42, 5, 0, 0, 0, 0, 0];
        rows(&table, Protocol::Tcp, false, &mut list);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].local, "127.0.0.1:8080".parse().unwrap());
        assert_eq!(list[0].state, Some("established"));
        assert_eq!(list[0].pid, Some(42));
        let six = u32::from_ne_bytes([0, 0, 0, 1]);
        rows(
            &[1, 0, 0, 0, six, 0, port, 7],
            Protocol::Udp,
            true,
            &mut list,
        );
        assert_eq!(list[1].local, "[::1]:8080".parse().unwrap());
        assert_eq!((list[1].remote, list[1].state), (None, None));
        // A count larger than the table.
        rows(&[9, 0, 0, 0], Protocol::Udp, false, &mut list);
        assert_eq!(list.len(), 3);
        assert_eq!(list[2].pid, None);
        rows(&[], Protocol::Udp, false, &mut list);
        assert_eq!((state_name(0), state_name(13)), (None, None));
    }
}
