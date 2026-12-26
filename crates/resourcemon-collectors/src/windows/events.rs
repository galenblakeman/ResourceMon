//! Crashes, shutdowns and errors from the event logs of Windows. No text of an event is read beyond the few fields that
//! are named here, because others can contain paths and user names.
#![allow(unsafe_code)]

use std::time::{Duration, Instant, SystemTime};

use resourcemon_core::{Event, EventKind, Events, Failure, LogState};
use roxmltree::{Document, Node};
use windows::{
    Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, ERROR_TIMEOUT, FILETIME, SYSTEMTIME},
        System::{
            EventLog::{
                EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath,
                EvtQueryForwardDirection, EvtQueryReverseDirection, EvtRender, EvtRenderEventXml,
            },
            Time::SystemTimeToFileTime,
        },
    },
    core::{HSTRING, PCWSTR},
};

/// Of each log. Someone with more has seen enough.
const MAX_EVENTS: usize = 2_000;
const MAX_TIME: Duration = Duration::from_secs(5);
/// In UTF-16 units. Events are at most 64 KiB, and their XML is a little longer.
const MAX_XML: usize = 128 * 1024;
const MAX_NAME: usize = 260;

type Selector = (&'static str, &'static [u32]);

const APPLICATION: [Selector; 2] = [
    ("Application Error", &[1000]),
    ("Application Hang", &[1002]),
];
const SYSTEM: [Selector; 10] = [
    ("Microsoft-Windows-Kernel-Power", &[41]),
    ("EventLog", &[6008]),
    ("disk", &[7, 51, 153]),
    ("Ntfs", &[55, 98]),
    ("Display", &[4101]),
    ("Microsoft-Windows-WHEA-Logger", &[17, 18, 19, 47]),
    ("Microsoft-Windows-Kernel-Processor-Power", &[37]),
    ("Service Control Manager", &[7031, 7034]),
    ("Microsoft-Windows-Resource-Exhaustion-Detector", &[2004]),
    ("Microsoft-Windows-WindowsUpdateClient", &[19, 20]),
];

fn kind(source: &str, id: u32, level: u32) -> Option<EventKind> {
    Some(match (source, id) {
        ("Application Error", 1000) => EventKind::Crash,
        ("Application Hang", 1002) => EventKind::Hang,
        ("Microsoft-Windows-Kernel-Power", 41) | ("EventLog", 6008) => EventKind::LostPower,
        ("Microsoft-Windows-WHEA-Logger", _) => EventKind::Hardware,
        ("disk", _) => EventKind::Disk,
        // A storage reset, written by the driver of the disk. Parts of Windows use the number for something else.
        (source, 129) if !source.starts_with("Microsoft-Windows-") => EventKind::Disk,
        // The same number also says that a volume is healthy.
        ("Ntfs", _) if (1..=3).contains(&level) => EventKind::FileSystem,
        ("Display", 4101) => EventKind::Display,
        ("Microsoft-Windows-Kernel-Processor-Power", 37) => EventKind::ProcessorLimited,
        ("Service Control Manager", _) => EventKind::ServiceFailed,
        ("Microsoft-Windows-Resource-Exhaustion-Detector", _) => EventKind::LowMemory,
        ("Microsoft-Windows-WindowsUpdateClient", 20) => EventKind::UpdateFailed,
        ("Microsoft-Windows-WindowsUpdateClient", 19) => EventKind::UpdateInstalled,
        ("User32", 1074) => EventKind::ShutDown,
        _ => return None,
    })
}

struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from `EvtQuery` or `EvtNext`, and is closed only here.
        let _ = unsafe { EvtClose(self.0) };
    }
}

/// Everything since some time ago until some time ago. Takes up to some seconds.
pub fn read(since: Duration, until: Duration) -> Events {
    let system = SYSTEM.into_iter();
    let system: Vec<Selector> = system
        .chain([("User32", &[1074][..]), ("", &[129])])
        .collect();
    let mut events = Events::default();
    for (name, selectors) in [("Application", &APPLICATION[..]), ("System", &system)] {
        let deadline = Instant::now() + MAX_TIME;
        let mut log = LogState {
            name: name.into(),
            ..Default::default()
        };
        let query = query(name, selectors, since, until);
        let before = events.list.len();
        let read = each(&query, EvtQueryReverseDirection.0, deadline, |event| {
            // Something odd in one event says nothing about the others.
            events.list.extend(event);
            log.limited = events.list.len() >= before + MAX_EVENTS;
            !log.limited
        });
        log.complete = read.is_some() && !log.limited;
        let all =
            format!("<QueryList><Query Path=\"{name}\"><Select>*</Select></Query></QueryList>");
        let mut oldest = None;
        let _ = each_xml(&all, EvtQueryForwardDirection.0, deadline, |xml| {
            oldest = Document::parse(xml).ok().and_then(|event| time(&event));
            false
        });
        log.oldest = oldest;
        events.logs.push(log);
    }
    events.tidy();
    events
}

/// The names are constants of this file, so nothing in them needs to be escaped.
fn query(log: &str, selectors: &[Selector], since: Duration, until: Duration) -> String {
    let (since, until) = (since.as_millis(), until.as_millis());
    let selects = selectors.iter().map(|(source, ids)| {
        let ids: Vec<String> = ids.iter().map(|id| format!("EventID={id}")).collect();
        let source = if source.is_empty() {
            String::new()
        } else {
            format!("Provider[@Name='{source}'] and ")
        };
        format!(
            "<Select>*[System[{source}({}) and TimeCreated[timediff(@SystemTime) &lt;= {since} and \
             timediff(@SystemTime) &gt;= {until}]]]</Select>",
            ids.join(" or ")
        )
    });
    let selects: String = selects.collect();
    format!("<QueryList><Query Path=\"{log}\">{selects}</Query></QueryList>")
}

/// Hands over events until `next` returns false. `None` if not all could be read.
fn each(
    query: &str,
    direction: u32,
    deadline: Instant,
    mut next: impl FnMut(Option<Event>) -> bool,
) -> Option<()> {
    each_xml(query, direction, deadline, |xml| next(parse(xml)))
}

fn each_xml(
    query: &str,
    direction: u32,
    deadline: Instant,
    mut next: impl FnMut(&str) -> bool,
) -> Option<()> {
    let query = HSTRING::from(query);
    let flags = EvtQueryChannelPath.0 | direction;
    // SAFETY: the text ends with a zero and lives longer than the call. No path is needed, because the query has it.
    let result = unsafe { EvtQuery(None, PCWSTR::null(), &query, flags) }.ok()?;
    let result = Handle(result);
    let mut buffer = vec![0_u16; 4_096];
    loop {
        if Instant::now() > deadline {
            return None;
        }
        let (mut handles, mut count) = ([0_isize; 16], 0);
        // SAFETY: the array takes as many handles as its length says.
        match unsafe { EvtNext(result.0, &mut handles, 100, 0, &mut count) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() => return Some(()),
            Err(error) if error.code() == ERROR_TIMEOUT.to_hresult() => continue,
            Err(_) => return None,
        }
        // All are owned before any is used, so that leaving early closes them.
        let handles = handles.iter().take(count as usize);
        let handles: Vec<Handle> = handles.map(|handle| Handle(EVT_HANDLE(*handle))).collect();
        for event in &handles {
            if let Some(xml) = render(event, &mut buffer)
                && !next(&xml)
            {
                return Some(());
            }
        }
    }
}

fn render(event: &Handle, buffer: &mut Vec<u16>) -> Option<String> {
    let (mut bytes, mut properties) = (0, 0);
    for _ in 0..2 {
        let size = (buffer.len() * 2) as u32;
        let to = Some(buffer.as_mut_ptr().cast());
        // SAFETY: the buffer has `size` bytes, and Windows writes no more than that.
        let done = unsafe {
            EvtRender(
                None,
                event.0,
                EvtRenderEventXml.0,
                size,
                to,
                &mut bytes,
                &mut properties,
            )
        };
        let units = bytes as usize / 2;
        if done.is_ok() {
            let text = String::from_utf16_lossy(buffer.get(..units)?);
            return Some(text.trim_end_matches('\0').to_owned());
        }
        if units <= buffer.len() || units > MAX_XML {
            return None;
        }
        buffer.resize(units, 0);
    }
    None
}

fn child<'a>(of: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    of.children().find(|child| child.tag_name().name() == name)
}

fn time(event: &Document) -> Option<SystemTime> {
    let system = child(event.root_element(), "System")?;
    from_text(child(system, "TimeCreated")?.attribute("SystemTime")?)
}

fn parse(xml: &str) -> Option<Event> {
    let event = Document::parse(xml).ok()?;
    let system = child(event.root_element(), "System")?;
    let text = |name| {
        child(system, name)
            .and_then(|node| node.text())
            .unwrap_or_default()
    };
    let source = child(system, "Provider")?.attribute("Name")?;
    let id = text("EventID").trim().parse().ok()?;
    let kind = kind(source, id, text("Level").trim().parse().unwrap_or(0))?;
    let failure = match kind {
        EventKind::Crash | EventKind::Hang => Some(failure(&event, kind)?),
        _ => None,
    };
    Some(Event {
        time: time(&event)?,
        kind,
        source: source.chars().take(MAX_NAME).collect(),
        id,
        failure,
    })
}

/// Names and versions without the paths beside them.
fn failure(event: &Document, kind: EventKind) -> Option<Failure> {
    let data = child(event.root_element(), "EventData")?;
    let fields: Vec<Node> = data
        .children()
        .filter(|node| node.tag_name().name() == "Data")
        .collect();
    let field = |name: &str, place: usize| {
        let named = fields
            .iter()
            .find(|field| field.attribute("Name") == Some(name));
        // Older versions of Windows give them no names, but the same order.
        let by_place = || {
            fields
                .get(place)
                .filter(|field| field.attribute("Name").is_none())
        };
        let text = named
            .or_else(by_place)
            .and_then(|field| field.text())
            .unwrap_or_default()
            .trim();
        // A name that is a path would tell too much.
        let text = text.rsplit(['\\', '/']).next().unwrap_or_default();
        text.chars()
            .filter(|c| !c.is_control())
            .take(MAX_NAME)
            .collect::<String>()
    };
    let mut failure = Failure {
        app: field("AppName", 0),
        app_version: field("AppVersion", 1),
        ..Default::default()
    };
    if kind == EventKind::Crash {
        failure.module = field("ModuleName", 3);
        failure.module_version = field("ModuleVersion", 4);
        failure.code = field("ExceptionCode", 6);
        failure.offset = field("FaultingOffset", 7);
    }
    (!failure.app.is_empty()).then_some(failure)
}

/// Such as `2026-01-31T08:30:00.1234567Z`.
fn from_text(text: &str) -> Option<SystemTime> {
    let mut parts = text
        .split(|c: char| !c.is_ascii_digit())
        .map(str::parse::<u16>);
    let mut part = || parts.next()?.ok();
    let date = SYSTEMTIME {
        wYear: part()?,
        wMonth: part()?,
        wDay: part()?,
        wHour: part()?,
        wMinute: part()?,
        wSecond: part()?,
        ..Default::default()
    };
    let mut file = FILETIME::default();
    // SAFETY: both are plain values that live longer than the call, which refuses dates that do not exist.
    unsafe { SystemTimeToFileTime(&date, &mut file) }.ok()?;
    let ticks = u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime);
    // Windows counts from 1601.
    let since = (ticks / 10_000_000).checked_sub(11_644_473_600)?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(since))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xml(source: &str, id: u32, level: u32, data: &str) -> String {
        format!(
            "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='{source}'/>\
             <EventID Qualifiers='0'>{id}</EventID><Level>{level}</Level>\
             <TimeCreated SystemTime='2026-01-31T08:30:05.1234567Z'/></System><EventData>{data}</EventData></Event>"
        )
    }

    #[test]
    fn reads_the_logs_of_this_computer() {
        let day = Duration::from_secs(86_400);
        let events = read(30 * day, Duration::ZERO);
        assert_eq!(events.logs.len(), 2);
        for log in &events.logs {
            assert!(log.complete || log.limited, "{log:?}");
            assert!(log.oldest.is_some_and(|oldest| oldest < SystemTime::now()));
        }
        let from = SystemTime::now() - 31 * day;
        assert!(events.list.iter().all(|event| event.time > from));
        assert!(events.list.is_sorted_by(|a, b| a.time >= b.time));
        let earlier = read(30 * day, 29 * day);
        assert!(earlier.list.len() <= events.list.len());
    }

    #[test]
    fn a_crash_tells_its_signature_and_no_path() {
        let named = "<Data Name='AppName'>C:\\Users\\somebody\\a.exe</Data><Data Name='AppVersion'>1.2</Data>\
                     <Data Name='ModuleName'>b.dll</Data><Data Name='ExceptionCode'>c0000005</Data>";
        let event = parse(&xml("Application Error", 1000, 2, named)).unwrap();
        let failure = event.failure.unwrap();
        assert_eq!(
            (failure.app.as_str(), failure.module.as_str()),
            ("a.exe", "b.dll")
        );
        assert_eq!(failure.code, "c0000005");
        let old = "<Data>a.exe</Data><Data>1</Data><Data>0</Data><Data>c.dll</Data>";
        let event = parse(&xml("Application Error", 1000, 2, old)).unwrap();
        assert_eq!(event.failure.unwrap().module, "c.dll");
        assert_eq!(parse(&xml("Application Error", 1000, 2, "")), None);
    }

    #[test]
    fn a_healthy_volume_is_no_error() {
        assert_eq!(parse(&xml("Ntfs", 98, 4, "")), None);
        assert!(parse(&xml("Ntfs", 98, 2, "")).is_some());
        for source in [
            "Microsoft-Windows-Time-Service",
            "Microsoft-Windows-Hyper-V-Hypervisor",
        ] {
            assert_eq!(parse(&xml(source, 129, 3, "")), None);
        }
        assert_eq!(
            parse(&xml("stornvme", 129, 3, "")).unwrap().kind,
            EventKind::Disk
        );
        assert_eq!(parse("<Event/>"), None);
    }

    #[test]
    fn times_are_universal() {
        let known = SystemTime::UNIX_EPOCH + Duration::from_secs(1_769_848_205);
        assert_eq!(from_text("2026-01-31T08:30:05.1234567Z"), Some(known));
        for wrong in ["", "2026-02-31T08:30:05Z", "yesterday", "2026-01-31"] {
            assert_eq!(from_text(wrong), None, "{wrong}");
        }
    }
}
