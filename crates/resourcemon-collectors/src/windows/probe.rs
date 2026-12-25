//! Asking an address for one echo, which needs no administrator rights.
#![allow(unsafe_code)]

use std::{
    ffi::c_void,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
};

use resourcemon_core::ProbeOutcome;
use windows::Win32::{
    Foundation::{GetLastError, HANDLE},
    NetworkManagement::IpHelper::{
        ICMP_ECHO_REPLY, ICMPV6_ECHO_REPLY_LH, IP_REQ_TIMED_OUT, IP_SUCCESS, Icmp6CreateFile,
        Icmp6SendEcho2, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
    },
    Networking::WinSock::{AF_INET6, SOCKADDR_IN6},
};

const LIMIT_MS: u32 = 1_000;
/// Enough for one reply of either kind, its data and the block that Windows adds.
const REPLY: usize = 256;

struct Echoes(HANDLE);

impl Drop for Echoes {
    fn drop(&mut self) {
        // SAFETY: the handle is open and belongs to this value alone.
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}

/// Waits for the name to be found, and then a second at most.
pub fn ask(target: &str) -> ProbeOutcome {
    let found = (target, 0).to_socket_addrs();
    let Some(address) = found.ok().and_then(|mut found| found.next()) else {
        return ProbeOutcome::Unavailable;
    };
    let answer = match address {
        SocketAddr::V4(address) => v4(*address.ip()),
        SocketAddr::V6(address) => v6(*address.ip(), address.scope_id()),
    };
    match answer {
        Ok((IP_SUCCESS, milliseconds)) => ProbeOutcome::Reply(milliseconds.into()),
        Ok((IP_REQ_TIMED_OUT, _)) | Err(IP_REQ_TIMED_OUT) => ProbeOutcome::Timeout,
        _ => ProbeOutcome::Unavailable,
    }
}

/// The status of the reply and its milliseconds, or the error of Windows.
type Answer = Result<(u32, u32), u32>;

fn failed() -> u32 {
    // SAFETY: has no preconditions.
    unsafe { GetLastError() }.0
}

fn v4(address: Ipv4Addr) -> Answer {
    // SAFETY: has no preconditions. The handle belongs to the new value alone.
    let echoes = Echoes(unsafe { IcmpCreateFile() }.map_err(|_| failed())?);
    // Aligned for the reply.
    let mut reply = [0_u64; REPLY / 8];
    // SAFETY: the handle is open, no data is sent, and `reply` has the size that is given.
    let count = unsafe {
        IcmpSendEcho(
            echoes.0,
            u32::from_ne_bytes(address.octets()),
            std::ptr::null(),
            0,
            None,
            reply.as_mut_ptr().cast::<c_void>(),
            REPLY as u32,
            LIMIT_MS,
        )
    };
    if count == 0 {
        return Err(failed());
    }
    // SAFETY: Windows wrote one reply to the aligned buffer, which is larger than it.
    let reply = unsafe { reply.as_ptr().cast::<ICMP_ECHO_REPLY>().read() };
    Ok((reply.Status, reply.RoundTripTime))
}

fn v6(address: Ipv6Addr, scope: u32) -> Answer {
    // SAFETY: has no preconditions. The handle belongs to the new value alone.
    let echoes = Echoes(unsafe { Icmp6CreateFile() }.map_err(|_| failed())?);
    let from = SOCKADDR_IN6 {
        sin6_family: AF_INET6,
        ..Default::default()
    };
    let mut to = from;
    to.sin6_addr.u.Byte = address.octets();
    to.Anonymous.sin6_scope_id = scope;
    let mut reply = [0_u64; REPLY / 8];
    // SAFETY: the handle is open, both addresses outlive the call, no data is sent, and `reply` has the size that is
    // given. Without an event and a routine, the call returns only when it is done.
    let count = unsafe {
        Icmp6SendEcho2(
            echoes.0,
            None,
            None,
            None,
            &from,
            &to,
            std::ptr::null(),
            0,
            None,
            reply.as_mut_ptr().cast::<c_void>(),
            REPLY as u32,
            LIMIT_MS,
        )
    };
    if count == 0 {
        return Err(failed());
    }
    // SAFETY: Windows wrote one reply to the aligned buffer, which is larger than it.
    let reply = unsafe { reply.as_ptr().cast::<ICMPV6_ECHO_REPLY_LH>().read() };
    Ok((reply.Status, reply.RoundTripTime))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stays on this computer.
    #[test]
    fn this_computer_answers_and_a_made_up_name_does_not() {
        for own in ["127.0.0.1", "::1"] {
            let outcome = ask(own);
            assert!(
                matches!(outcome, ProbeOutcome::Reply(0.0..=1_000.0)),
                "{own}: {outcome:?}"
            );
        }
        // No name may contain this, so nobody is asked for it.
        assert_eq!(ask("not a name"), ProbeOutcome::Unavailable);
    }
}
