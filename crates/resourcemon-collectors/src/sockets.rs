//! Reads the lists of sockets in `/proc/net` on Linux.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use resourcemon_core::{Connection, Protocol};

/// The sockets in one of the files, each with the number that `/proc/<pid>/fd` refers to.
pub fn parse(text: &str, protocol: Protocol) -> impl Iterator<Item = (u64, Connection)> {
    text.lines().skip(1).filter_map(move |line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (local, remote) = (address(fields.get(1)?)?, address(fields.get(2)?)?);
        let state = state_name(fields.get(3)?);
        let connection = Connection {
            protocol,
            local,
            remote: Some(remote).filter(|remote| protocol == Protocol::Tcp && remote.port() != 0),
            state: (protocol == Protocol::Tcp).then_some(state),
            pid: None,
        };
        Some((fields.get(9)?.parse().ok()?, connection))
    })
}

/// The number of a socket that `/proc/<pid>/fd` links to, such as `socket:[34567]`.
pub fn number(link: &[u8]) -> Option<u64> {
    let number = link.strip_prefix(b"socket:[")?.strip_suffix(b"]")?;
    std::str::from_utf8(number).ok()?.parse().ok()
}

/// Such as `0100007F:1F90`. The address is in groups of four bytes, each written as a number.
fn address(text: &str) -> Option<SocketAddr> {
    let (address, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let (groups, []) = address.as_bytes().as_chunks::<8>() else {
        return None;
    };
    let mut bytes = Vec::with_capacity(16);
    for group in groups {
        let number = u32::from_str_radix(std::str::from_utf8(group).ok()?, 16).ok()?;
        bytes.extend(number.to_ne_bytes());
    }
    if let Ok(four) = <[u8; 4]>::try_from(&bytes[..]) {
        Some((Ipv4Addr::from(four), port).into())
    } else {
        let sixteen = <[u8; 16]>::try_from(&bytes[..]).ok()?;
        Some((Ipv6Addr::from(sixteen), port).into())
    }
}

fn state_name(state: &str) -> &'static str {
    match state {
        "01" => "established",
        "02" => "opening",
        "03" | "0C" => "answering",
        "06" => "waiting after closing",
        "07" => "closed",
        "08" => "closed by the other side",
        "0A" => "listening",
        _ => "closing",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_links_to_sockets_have_a_number() {
        assert_eq!(number(b"socket:[34567]"), Some(34_567));
        for link in [&b"pipe:[1]"[..], b"socket:[1", b"socket:[x]", b"/dev/null"] {
            assert_eq!(number(link), None);
        }
    }

    #[test]
    #[cfg(target_endian = "little")]
    fn reads_both_kinds_of_address_and_skips_damaged_lines() {
        let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 34567 1 0 100 0 0 10 0
   1: 0100007F:1F90 0200007F:D431 01 00000000:00000000 00:00000000 00000000  1000        0 34568 1 0 20 4 30 10 -1
   2: nonsense
   3: 00000000000000000000000001000000:0050 00000000000000000000000000000000:0000 0A 0:0 0:0 0 0 0 77 1
   4: 01000:0050 0100007F:0000 0A 0:0 0:0 0 0 0 78 1
";
        let all: Vec<_> = parse(text, Protocol::Tcp).collect();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].0, 34_567);
        assert_eq!(all[0].1.local, "127.0.0.1:8080".parse().unwrap());
        assert_eq!(all[0].1.remote, None);
        assert_eq!(all[0].1.state, Some("listening"));
        assert_eq!(all[1].1.remote, Some("127.0.0.2:54321".parse().unwrap()));
        assert_eq!(all[2].1.local, "[::1]:80".parse().unwrap());
        let udp = parse(text, Protocol::Udp).nth(1).unwrap().1;
        assert_eq!((udp.state, udp.remote), (None, None));
    }
}
