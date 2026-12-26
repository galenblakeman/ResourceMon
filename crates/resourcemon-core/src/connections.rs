//! Network connections, and which program has them.

use std::{collections::HashMap, net::SocketAddr, sync::Arc};

use crate::ProcessSample;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Protocol {
    Tcp,
    Udp,
}

impl Protocol {
    pub fn name(self) -> &'static str {
        match self {
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
        }
    }
}

/// A TCP connection, a TCP port that listens, or a UDP port. The system does not count the traffic of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Connection {
    pub protocol: Protocol,
    pub local: SocketAddr,
    /// Only for TCP connections. UDP has no fixed other side.
    pub remote: Option<SocketAddr>,
    /// Only for TCP.
    pub state: Option<&'static str>,
    /// `None` if no process has it any more, or the system does not tell.
    pub pid: Option<u32>,
}

/// All connections at one moment.
#[derive(Debug, Clone, Default)]
pub struct Connections {
    pub list: Vec<Connection>,
    /// Whether each kind could be read completely.
    pub ipv4: bool,
    pub ipv6: bool,
    /// Whether the system told only about the programs of this user.
    pub own_only: bool,
}

/// The connections of all processes with one name.
#[derive(Debug, Clone, Default)]
pub struct Endpoints {
    /// `None` for those whose process is not known.
    pub name: Option<Arc<str>>,
    pub pids: Vec<u32>,
    pub connections: Vec<Connection>,
}

impl Endpoints {
    pub fn count(&self, protocol: Protocol) -> usize {
        let connections = self.connections.iter();
        connections.filter(|one| one.protocol == protocol).count()
    }
}

/// Puts the connections of each program together, those with the most first.
pub fn by_program(connections: &[Connection], processes: &[ProcessSample]) -> Vec<Endpoints> {
    let names = processes.iter();
    let names: HashMap<u32, &Arc<str>> = names
        .map(|process| (process.key.pid, &process.name))
        .collect();
    let mut places: HashMap<Option<&str>, usize> = HashMap::new();
    let mut programs: Vec<Endpoints> = Vec::new();
    for connection in connections {
        let name = connection.pid.and_then(|pid| names.get(&pid).copied());
        let place = *places.entry(name.map(|name| &**name)).or_insert_with(|| {
            programs.push(Endpoints {
                name: name.cloned(),
                ..Default::default()
            });
            programs.len() - 1
        });
        let program = &mut programs[place];
        program.connections.push(*connection);
        if let Some(pid) = connection.pid
            && !program.pids.contains(&pid)
        {
            program.pids.push(pid);
        }
    }
    programs.sort_by(|a, b| {
        let order = b.connections.len().cmp(&a.connections.len());
        order.then_with(|| a.name.cmp(&b.name))
    });
    programs
}

/// Who has a local port. Each process once for each protocol and state.
pub fn port_owners(connections: &[Connection], port: u16) -> Vec<Connection> {
    let mut owners: Vec<Connection> = Vec::new();
    for connection in connections {
        let same = |known: &Connection| {
            (known.pid, known.protocol, known.state)
                == (connection.pid, connection.protocol, connection.state)
        };
        if connection.local.port() == port && !owners.iter().any(same) {
            owners.push(*connection);
        }
    }
    owners
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProcessKey;

    fn connection(protocol: Protocol, port: u16, pid: Option<u32>) -> Connection {
        Connection {
            protocol,
            local: ([127, 0, 0, 1], port).into(),
            remote: None,
            state: (protocol == Protocol::Tcp).then_some("listening"),
            pid,
        }
    }

    fn process(pid: u32, name: &str) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, started: 1 },
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn processes_of_one_program_are_together_and_unknown_ones_apart() {
        let connections = [
            connection(Protocol::Tcp, 80, Some(1)),
            connection(Protocol::Udp, 53, Some(2)),
            connection(Protocol::Tcp, 81, Some(3)),
            connection(Protocol::Tcp, 82, Some(3)),
            connection(Protocol::Tcp, 83, None),
            connection(Protocol::Tcp, 84, Some(99)),
        ];
        let processes = [process(1, "web"), process(2, "dns"), process(3, "web")];
        let programs = by_program(&connections, &processes);
        let names: Vec<_> = programs.iter().map(|one| one.name.as_deref()).collect();
        assert_eq!(names, [Some("web"), None, Some("dns")]);
        assert_eq!(programs[0].pids, [1, 3]);
        assert_eq!(programs[0].count(Protocol::Tcp), 3);
        assert_eq!(programs[0].count(Protocol::Udp), 0);
        assert_eq!(
            programs[1].pids,
            [99],
            "the ID of a process that is not listed is kept"
        );
        assert!(by_program(&[], &processes).is_empty());
    }

    #[test]
    fn a_port_names_each_process_once() {
        let connections = [
            connection(Protocol::Tcp, 80, Some(1)),
            connection(Protocol::Tcp, 80, Some(1)),
            connection(Protocol::Udp, 80, Some(1)),
            connection(Protocol::Tcp, 80, Some(2)),
            connection(Protocol::Tcp, 81, Some(3)),
        ];
        assert_eq!(port_owners(&connections, 80).len(), 3);
        assert!(port_owners(&connections, 82).is_empty());
    }
}
