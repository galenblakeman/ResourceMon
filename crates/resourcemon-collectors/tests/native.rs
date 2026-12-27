//! Checks real readings on whichever platform runs the tests. Assertions hold on virtual machines too.

use std::{thread, time::Duration};

use resourcemon_collectors::SystemCollector;
use resourcemon_core::Collector;

#[test]
fn reads_this_machine() {
    let mut collector = SystemCollector::new().expect("this platform should be supported");
    let first = collector.collect();
    assert_eq!(first.system.cpu.total, None, "usage needs two readings");
    assert!(first.system.disks.iter().all(|disk| disk.read.is_none()));

    thread::sleep(Duration::from_millis(500));
    let snapshot = collector.collect();
    let system = &snapshot.system;

    assert!(system.elapsed > first.system.elapsed);
    assert!(system.uptime_seconds.is_some_and(|seconds| seconds > 0));
    assert!(!snapshot.info.os.is_empty());

    let total = system.cpu.total.expect("CPU usage");
    assert!((0.0..=100.0).contains(&total));
    assert_eq!(system.cpu.logical.len(), snapshot.info.logical_processors);
    assert!(
        system
            .cpu
            .logical
            .iter()
            .all(|cpu| (0.0..=100.0).contains(cpu))
    );

    let memory = system.memory;
    assert!(memory.total > 0);
    assert!(memory.used > 0 && memory.used <= memory.total);
    assert!(
        memory.used + memory.available <= memory.total,
        "memory cannot be both in use and available: {memory:?}"
    );
    assert!(
        memory
            .swap_used
            .is_none_or(|used| used <= memory.swap_total)
    );

    assert!(system.disks.iter().all(|disk| disk.available <= disk.total));
    if cfg!(target_os = "macos") {
        let startup = system.disks.iter().find(|disk| &*disk.id == "/");
        assert!(startup.is_some_and(|disk| !disk.read_only));
    }
    assert!(system.disks.iter().all(|disk| {
        disk.active
            .is_none_or(|active| (0.0..=100.0).contains(&active))
    }));
    assert!(
        system
            .cpu
            .clock_mhz
            .is_none_or(|mhz| (50.0..20_000.0).contains(&mhz))
    );
    assert!(system.networks.iter().all(|network| {
        network.link_bits_per_second != Some(0)
            && network.receive.is_none_or(|rate| rate >= 0.0)
            && network.transmit.is_none_or(|rate| rate >= 0.0)
    }));
    assert!(
        system
            .gpus
            .iter()
            .all(|gpu| gpu.usage.is_none_or(|usage| (0.0..=100.0).contains(&usage)))
    );

    let processes = snapshot.processes.expect("process list");
    let own = processes
        .iter()
        .find(|process| process.key.pid == std::process::id())
        .expect("this test's process");
    assert!(own.usage.memory.is_some_and(|memory| memory > 0));
    assert!(own.usage.cpu.is_some());
    let started = resourcemon_collectors::started(own.key).expect("start time");
    let age = started.elapsed().expect("a start in the past");
    assert!(age.as_secs() < 3_600, "{age:?}");
    assert!(!system.apps.top.is_empty());
    if cfg!(windows) {
        assert!(own.usage.threads.is_some() && own.usage.handles.is_some());
        assert!(own.usage.read.is_some() && own.parent.is_some());
        assert!(system.cpu.kernel.is_some());
        let committed = system.memory.committed_percent().expect("committed memory");
        assert!((1.0..=100.0).contains(&committed));
        assert!(system.memory.paging.is_some_and(|reads| reads >= 0.0));
        let (standby, free) = (system.memory.standby.unwrap(), system.memory.free.unwrap());
        assert!(standby > 0 && standby + free <= system.memory.total);
        assert!(system.memory.modified.is_some());
    }
    if cfg!(unix) {
        let (user, kernel) = (system.cpu.user.unwrap(), system.cpu.kernel.unwrap());
        assert!(user >= 0.0 && kernel >= 0.0 && user + kernel <= 100.1);
        let cached = system.memory.cached.expect("cached files");
        assert!(cached > 0 && cached <= system.memory.total);
        assert!(system.disks.iter().all(|disk| {
            disk.response_ms
                .is_none_or(|time| time.is_finite() && time >= 0.0)
        }));
    }
    if cfg!(target_os = "macos") {
        assert!(system.memory.pressure_level.is_some());
        let compressed = system.memory.compressed.expect("compressed memory");
        assert!(compressed <= system.memory.total);
    }
    assert!(!own.name.is_empty());
}

#[test]
fn a_busy_thread_shows_up_on_the_logical_processors() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    let stop = AtomicBool::new(false);
    let logical = thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(Relaxed) {
                std::hint::spin_loop();
            }
        });
        let mut collector = SystemCollector::new().unwrap();
        collector.collect();
        thread::sleep(Duration::from_secs(1));
        let logical = collector.collect().system.cpu.logical;
        stop.store(true, Relaxed);
        logical
    });
    // The system may move the thread from one to another.
    assert!(logical.iter().sum::<f32>() > 50.0, "{logical:?}");
}

#[test]
fn this_program_does_not_end_itself() {
    let own = resourcemon_core::ProcessKey {
        pid: std::process::id(),
        started: 0,
    };
    assert_eq!(
        resourcemon_collectors::end_processes(&[own]).unwrap_err().0,
        own
    );
}

#[test]
fn the_identity_of_a_process_is_read_only_for_the_right_one() {
    let mut collector = SystemCollector::new().unwrap();
    let processes = collector.collect().processes.unwrap();
    let mut own = processes.iter().map(|process| process.key);
    let own = own.find(|key| key.pid == std::process::id()).unwrap();
    let identity = resourcemon_collectors::identity(own);
    assert!(identity.command_line.unwrap().contains("native"));
    let user = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" });
    if let Ok(user) = user {
        assert_eq!(identity.user, Some(user));
    }
    let another = resourcemon_core::ProcessKey { started: 1, ..own };
    #[cfg(windows)]
    {
        use resourcemon_core::Signature;
        assert!(identity.session.is_some() && identity.elevated.is_some());
        assert_eq!(resourcemon_collectors::signature(own), Signature::Missing);
        assert_eq!(
            resourcemon_collectors::signature(another),
            Signature::Unknown
        );
    }
    let none = resourcemon_collectors::identity(another);
    assert!(none.command_line.is_none() && none.user.is_none() && none.session.is_none());
}

#[test]
#[cfg(target_os = "macos")]
fn lists_the_jobs_and_startup_items_of_macos() {
    use resourcemon_core::{RUNNING, StartupSource};

    let jobs = resourcemon_collectors::services().expect("jobs");
    let mut names: Vec<_> = jobs.iter().map(|job| &job.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), jobs.len(), "pins and rules go by name");
    for system in [true, false] {
        let mut some = jobs.iter();
        assert!(some.any(|job| {
            job.name.starts_with("system/") == system && job.state == RUNNING && job.pid.is_some()
        }));
    }
    let startup = resourcemon_collectors::startup().expect("startup items");
    let of = |source| startup.apps.iter().filter(move |app| app.source == source);
    assert!(of(StartupSource::MacOsDaemon).count() > 50);
    assert!(of(StartupSource::MacOsDaemon).any(|app| app.enabled == Some(true)));
    assert!(of(StartupSource::MacOsAgent).any(|app| app.program.is_some()));
}

#[test]
fn finds_its_own_connections() {
    use std::net::{TcpListener, TcpStream, UdpSocket};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let there = listener.local_addr().unwrap();
    let client = TcpStream::connect(there).unwrap();
    let _server = listener.accept().unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let all = resourcemon_collectors::connections().unwrap();
    assert!(all.ipv4);
    let own = all.list.iter();
    let own = own.filter(|connection| connection.pid == Some(std::process::id()));
    let own: Vec<_> = own.collect();
    assert!(own.iter().any(|one| {
        one.local == there && one.remote.is_none() && one.state == Some("listening")
    }));
    assert!(own.iter().any(|one| {
        Some(one.local) == client.local_addr().ok()
            && one.remote == Some(there)
            && one.state == Some("established")
    }));
    let udp = udp.local_addr().unwrap();
    assert!(
        own.iter()
            .any(|one| one.local == udp && one.protocol == resourcemon_core::Protocol::Udp)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn systemd_tells_about_its_services() {
    use resourcemon_core::RUNNING;

    // Containers often run without it.
    if !std::path::Path::new("/run/systemd/system").exists() {
        return;
    }
    let services = resourcemon_collectors::services().expect("services");
    let running = services.iter().filter(|one| one.state == RUNNING);
    let hosts: Vec<u32> = running.filter_map(|one| one.pid).collect();
    assert!(!hosts.is_empty(), "{services:?}");
    assert!(services.iter().any(|one| one.start.is_some()));
    let snapshot = SystemCollector::new().unwrap().collect();
    let processes = snapshot.processes.expect("processes");
    let known = processes
        .iter()
        .filter(|one| hosts.contains(&one.key.pid) && one.private.is_some());
    // Some may have ended since.
    assert!(known.count() * 2 > hosts.len());
}

#[cfg(target_os = "linux")]
#[test]
fn autostart_folders_can_be_read() {
    let startup = resourcemon_collectors::startup().expect("startup apps");
    assert!(startup.apps.iter().all(|app| !app.name.is_empty()));
}
