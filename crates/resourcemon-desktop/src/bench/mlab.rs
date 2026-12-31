//! The speed test of M-Lab (ndt7): one WebSocket for each direction, full for ten seconds.

use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use tungstenite::{
    Bytes, ClientRequestBuilder, Error, Message, WebSocket, client::client_with_config, http::Uri,
    protocol::WebSocketConfig, protocol::frame::coding::CloseCode,
};

use super::{End, Progress, network};
use crate::{http, lang::tr, tf};

const LOCATE: &str = "https://locate.measurementlab.net/v2/nearest/ndt/ndt7";
/// The addresses of its answer, which are also the names that they have there.
const PATHS: [&str; 2] = ["/ndt/v7/download", "/ndt/v7/upload"];
const PROTOCOL: &str = "net.measurementlab.ndt.v7";
const CONNECT: Duration = Duration::from_secs(10);
/// Sending ends after ten seconds. The server ends it in the other direction.
const SENDING: f64 = 10.0;
const LIMIT: f64 = 13.0;
/// No server sends larger messages.
const LARGEST: usize = 16 << 20;

pub fn run(progress: &Progress) -> Result<(), End> {
    progress.update(|findings| findings.step = tr("Finding a test server").into());
    let mut response = http::agent(CONNECT)
        .get(LOCATE)
        .call()
        .map_err(|error| failed(progress, error))?;
    let answer = response.body_mut().with_config().limit(64 << 10);
    let answer = answer
        .read_to_vec()
        .map_err(|error| failed(progress, error))?;
    let none = || End::Failed(tr("No M-Lab test server is available. Try again later.").into());
    measure(progress, &servers(&answer).ok_or_else(none)?)
}

fn failed(progress: &Progress, error: impl std::fmt::Display) -> End {
    if progress.stopped() {
        End::Stopped
    } else {
        End::Failed(tf!("The speed test server did not answer: {error}.", error))
    }
}

/// Where to receive from and to send to: the first server with both, over an encrypted connection.
fn servers(answer: &[u8]) -> Option<[Uri; 2]> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let address = |result: &Value, path: &str| {
        let text = result["urls"][format!("wss://{path}")].as_str()?;
        let uri: Uri = text.parse().ok()?;
        let plain = !text.contains('#') && !uri.authority()?.as_str().contains('@');
        (plain && uri.scheme_str() == Some("wss") && uri.path() == path).then_some(uri)
    };
    let place = |uri: &Uri| Some((uri.host()?.to_ascii_lowercase(), uri.port_u16()));
    answer["results"].as_array()?.iter().find_map(|result| {
        let [down, up] = PATHS.map(|path| address(result, path));
        let (down, up) = (down?, up?);
        (place(&down)? == place(&up)?).then_some([down, up])
    })
}

fn measure(progress: &Progress, servers: &[Uri; 2]) -> Result<(), End> {
    progress.check()?;
    network::begin(progress, servers[0].host().unwrap_or_default());
    let (mut bytes, mut rtt, mut interrupted) = (0, None, false);
    for (uri, upload) in servers.iter().zip([false, true]) {
        network::direction(progress, upload);
        let moved = transfer(progress, uri, upload)?;
        bytes += moved.now.bytes;
        rtt = rtt.into_iter().chain(moved.rtt).min();
        interrupted |= moved.interrupted;
    }
    if bytes == 0 {
        let text = tr("The speed test server sent something else than it was asked for.");
        return Err(End::Failed(text.into()));
    }
    progress.update(|findings| {
        if let Some(rtt) = rtt {
            let name = tr("TCP latency").to_owned();
            let text = format!("{:.1} ms", rtt as f64 / 1e3);
            findings.lines.push((name, text));
        }
        let moved = format!("{:.1} MB", bytes as f64 / 1e6);
        findings.lines.push((tr("Data used").into(), moved));
    });
    if interrupted {
        let text = tr("The connection ended early. What was measured until then is below.");
        return Err(End::Failed(text.into()));
    }
    Ok(())
}

/// What arrived until a moment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Count {
    bytes: u64,
    seconds: f64,
}

impl Count {
    /// In megabits per second.
    fn speed(self) -> f64 {
        if self.seconds > 0.0 {
            self.bytes as f64 * 8.0 / 1e6 / self.seconds
        } else {
            0.0
        }
    }
}

struct Moved {
    now: Count,
    /// The shortest way there and back, in microseconds, as the server measured it.
    rtt: Option<u64>,
    interrupted: bool,
}

fn transfer(progress: &Progress, uri: &Uri, upload: bool) -> Result<Moved, End> {
    let failed = |error: &dyn std::fmt::Display| failed(progress, error);
    let host = uri.host().unwrap_or_default();
    let secure = uri.scheme_str() == Some("wss");
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    // shortcut: connects directly, add the system's proxy when somebody needs it.
    let mut addresses = (host, port)
        .to_socket_addrs()
        .map_err(|error| failed(&error))?;
    let mut last = io::Error::from(io::ErrorKind::HostUnreachable);
    let tcp = addresses.find_map(|address| {
        progress.check().ok()?;
        TcpStream::connect_timeout(&address, CONNECT / 2)
            .map_err(|error| last = error)
            .ok()
    });
    let tcp = tcp.ok_or_else(|| failed(&last))?;
    let prepared = tcp
        .set_read_timeout(Some(CONNECT))
        .and_then(|()| tcp.set_write_timeout(Some(CONNECT)))
        .and_then(|()| tcp.set_nodelay(true));
    prepared.map_err(|error| failed(&error))?;
    if secure {
        let tls = native_tls::TlsConnector::new().map_err(|error| failed(&error))?;
        let stream = tls.connect(host, tcp).map_err(|error| failed(&error))?;
        let mut socket = open(uri, stream).map_err(|error| failed(&error))?;
        let tcp = socket.get_ref().get_ref();
        tcp.set_nonblocking(true).map_err(|error| failed(&error))?;
        exchange(progress, &mut socket, upload)
    } else {
        let mut socket = open(uri, tcp).map_err(|error| failed(&error))?;
        let tcp = socket.get_ref();
        tcp.set_nonblocking(true).map_err(|error| failed(&error))?;
        exchange(progress, &mut socket, upload)
    }
}

fn open<S: Read + Write>(uri: &Uri, stream: S) -> Result<WebSocket<S>, String> {
    let request = ClientRequestBuilder::new(uri.clone())
        .with_header(
            "User-Agent",
            concat!("ResourceMon/", env!("CARGO_PKG_VERSION")),
        )
        .with_sub_protocol(PROTOCOL);
    let config = WebSocketConfig::default()
        .max_message_size(Some(LARGEST))
        .max_frame_size(Some(LARGEST));
    let opened = client_with_config(request, stream, Some(config));
    Ok(opened.map_err(|error| error.to_string())?.0)
}

/// The socket must not block, because in one direction both sides send.
fn exchange<S: Read + Write>(
    progress: &Progress,
    socket: &mut WebSocket<S>,
    upload: bool,
) -> Result<Moved, End> {
    // Zeros are as good as anything else, because they are encrypted.
    let payload = Bytes::from(vec![0; if upload { 256 << 10 } else { 0 }]);
    let (mut size, mut waiting, mut closing) = (8 << 10, false, !upload);
    let mut moved = Moved {
        now: Count::default(),
        rtt: None,
        interrupted: false,
    };
    let (mut shown, mut counter) = (Count::default(), None);
    let started = Instant::now();
    loop {
        progress.check()?;
        let seconds = started.elapsed().as_secs_f64();
        if seconds > LIMIT {
            moved.interrupted = true;
            break;
        }
        let mut idle = true;
        // The request to close can have to wait too.
        if waiting || !closing {
            let sent = if waiting {
                socket.flush()
            } else if seconds < SENDING {
                let message = Message::Binary(payload.slice(..size));
                size = (size * 2).min(payload.len());
                socket.send(message)
            } else {
                closing = true;
                socket.close(None)
            };
            match sent {
                Ok(()) => (idle, waiting) = (false, false),
                // It is kept, and goes out with the next flush.
                Err(Error::Io(error)) if blocked(&error) => waiting = true,
                // The server was first. Its reason is still to be read.
                Err(Error::ConnectionClosed | Error::AlreadyClosed | Error::Protocol(_)) => {
                    (closing, waiting) = (true, false);
                }
                Err(_) => {
                    moved.interrupted = true;
                    break;
                }
            }
        }
        match socket.read() {
            Ok(Message::Binary(_)) if upload => {
                let text = tr("The speed test server sent something else than it was asked for.");
                return Err(End::Failed(text.into()));
            }
            Ok(Message::Binary(data)) => {
                moved.now.bytes += data.len() as u64;
                moved.now.seconds = started.elapsed().as_secs_f64();
                idle = false;
            }
            Ok(Message::Text(text)) => {
                apply(&text, upload, &mut counter, &mut moved);
                idle = false;
            }
            Ok(Message::Close(reason)) => {
                moved.interrupted = reason.is_some_and(|reason| reason.code != CloseCode::Normal);
            }
            Ok(_) => {}
            Err(Error::Io(error)) if blocked(&error) => {}
            Err(Error::ConnectionClosed | Error::AlreadyClosed) => break,
            Err(_) => {
                moved.interrupted = true;
                break;
            }
        }
        if moved.now.seconds - shown.seconds >= 0.25 {
            show(progress, &mut shown, moved.now);
        }
        if idle {
            thread::sleep(Duration::from_millis(1));
        }
    }
    if moved.now.seconds - shown.seconds >= 0.05 {
        show(progress, &mut shown, moved.now);
    }
    Ok(moved)
}

fn blocked(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::WouldBlock
}

/// Adds a point with the speed since the last one, and shows the average until now.
fn show(progress: &Progress, shown: &mut Count, now: Count) {
    let since = Count {
        bytes: now.bytes - shown.bytes,
        seconds: now.seconds - shown.seconds,
    };
    network::point(progress, now.seconds, since.speed(), now.speed());
    *shown = now;
}

/// Reads a measurement of the server. Sending counts what arrived there, not what this computer has queued.
fn apply(text: &str, upload: bool, counter: &mut Option<[&'static str; 2]>, moved: &mut Moved) {
    let Ok(answer) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let rtt = answer["TCPInfo"]["MinRTT"].as_u64().filter(|rtt| *rtt > 0);
    moved.rtt = moved.rtt.into_iter().chain(rtt).min();
    if !upload {
        return;
    }
    let count = |[section, bytes]: [&str; 2]| {
        let seconds = answer[section]["ElapsedTime"].as_u64()? as f64 / 1e6;
        let bytes = answer[section][bytes].as_u64().filter(|bytes| *bytes > 0)?;
        (seconds > 0.0 && seconds <= LIMIT).then_some(Count { bytes, seconds })
    };
    // The first one that is there, and then always the same.
    let known = [["AppInfo", "NumBytes"], ["TCPInfo", "BytesReceived"]];
    *counter = counter.or_else(|| known.into_iter().find(|name| count(*name).is_some()));
    if let Some(now) = counter.and_then(count)
        && now.seconds > moved.now.seconds
        && now.bytes >= moved.now.bytes
    {
        moved.now = now;
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use tungstenite::{
        accept_hdr,
        handshake::server::{Request, Response},
    };

    use super::*;

    /// A server on this computer for both directions. `rude` ends without a word, or sends what it must not.
    fn server(rude: bool) -> [Uri; 2] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let place = listener.local_addr().unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut upload = false;
                #[allow(clippy::result_large_err)]
                let answer = |request: &Request, mut response: Response| {
                    upload = request.uri().path() == PATHS[1];
                    let asked = &request.headers()["Sec-WebSocket-Protocol"];
                    assert_eq!(asked, PROTOCOL);
                    let headers = response.headers_mut();
                    headers.insert("Sec-WebSocket-Protocol", asked.clone());
                    Ok(response)
                };
                let mut socket = accept_hdr(stream.unwrap(), answer).unwrap();
                let (mut bytes, started) = (0, Instant::now());
                for step in 1..=20 {
                    if upload {
                        while started.elapsed() < Duration::from_millis(30) * step {
                            bytes += socket.read().map_or(0, |message| message.len());
                        }
                    } else {
                        let data = Message::Binary(vec![1; 64 << 10].into());
                        socket.send(data).unwrap();
                        thread::sleep(Duration::from_millis(30));
                    }
                    let elapsed = started.elapsed().as_micros();
                    let text = format!(
                        r#"{{"AppInfo":{{"NumBytes":{bytes},"ElapsedTime":{elapsed}}},
                            "TCPInfo":{{"MinRTT":{}}}}}"#,
                        9_000 - step
                    );
                    let _ = socket.send(text.into());
                }
                if rude {
                    let _ = upload.then(|| socket.send(Message::Binary(vec![1].into())));
                    continue;
                }
                let _ = socket.close(None);
                while socket.read().is_ok() {}
            }
        });
        PATHS.map(|path| format!("ws://{place}{path}").parse().unwrap())
    }

    #[test]
    fn both_directions_and_the_latency_are_measured() {
        let progress = Progress::default();
        measure(&progress, &server(false)).unwrap();
        let findings = progress.findings();
        let line = |name: &str| {
            let found = findings.lines.iter().find(|(other, _)| other == name);
            found.unwrap_or_else(|| panic!("{name}")).1.clone()
        };
        assert_eq!(line("Tested against"), "127.0.0.1");
        assert_eq!(line("TCP latency"), "9.0 ms");
        assert!(line("Upload").ends_with(" Mbit/s"));
        // 20 × 64 KiB in at least 0.57 seconds, the last one without its pause.
        let speed = line("Download").replace(" Mbit/s", "");
        assert!((1.0..18.5).contains(&speed.parse().unwrap()), "{speed}");
        for series in &findings.plots[0].series {
            assert!(series.points.len() >= 2, "{}", series.name);
        }
    }

    #[test]
    fn an_interruption_a_wrong_answer_and_a_stop_end_it() {
        let servers = server(true);
        let progress = Progress::default();
        network::begin(&progress, "");
        network::direction(&progress, false);
        let moved = transfer(&progress, &servers[0], false).ok().unwrap();
        assert!(moved.interrupted);
        assert_eq!(moved.now.bytes, 20 * (64 << 10), "what came until then");
        assert!(matches!(measure(&progress, &servers), Err(End::Failed(_))));
        progress.stop();
        assert!(matches!(measure(&progress, &servers), Err(End::Stopped)));
        assert!(matches!(
            transfer(&progress, &servers[1], true),
            Err(End::Stopped)
        ));
    }

    #[test]
    fn only_a_server_with_both_encrypted_addresses_is_used() {
        let result = |down: &str, up: &str| {
            format!(
                r#"{{"urls":{{"wss:///ndt/v7/download":"{down}","wss:///ndt/v7/upload":"{up}"}}}}"#
            )
        };
        let good = |host: &str| {
            result(
                &format!("wss://{host}/ndt/v7/download?access_token=a"),
                &format!("wss://{host}/ndt/v7/upload?access_token=b"),
            )
        };
        let read = |results: &[String]| {
            servers(format!(r#"{{"results":[{}]}}"#, results.join(",")).as_bytes())
        };
        let up = "wss://a.example/ndt/v7/upload";
        let bad = [
            result("ws://a.example/ndt/v7/download", up),
            result("wss://b.example/ndt/v7/download", up),
            result("wss://a.example:444/ndt/v7/download", up),
            result("wss://a.example/other", up),
            result("wss://me@a.example/ndt/v7/download", up),
            result("wss://a.example/ndt/v7/download#x", up),
            "{}".into(),
        ];
        assert_eq!(read(&bad), None);
        assert_eq!(servers(b""), None);
        assert_eq!(servers(b"[]"), None);
        let [down, up] = read(&[&bad[..], &[good("c.example")]].concat()).unwrap();
        assert_eq!(down, "wss://c.example/ndt/v7/download?access_token=a");
        assert_eq!(up, "wss://c.example/ndt/v7/upload?access_token=b");
    }

    #[test]
    fn the_counter_of_the_server_stays_the_same_one() {
        let mut moved = Moved {
            now: Count::default(),
            rtt: None,
            interrupted: false,
        };
        let mut counter = None;
        for text in [
            "no JSON",
            r#"{"TCPInfo":{"BytesReceived":1000,"ElapsedTime":1000000,"MinRTT":70}}"#,
            r#"{"AppInfo":{"NumBytes":9000,"ElapsedTime":2000000},"TCPInfo":{"MinRTT":50}}"#,
            r#"{"TCPInfo":{"BytesReceived":3000,"ElapsedTime":99000000,"MinRTT":0}}"#,
            r#"{"TCPInfo":{"BytesReceived":-1,"ElapsedTime":3000000}}"#,
            r#"{"TCPInfo":{"BytesReceived":2000,"ElapsedTime":2000000,"MinRTT":60}}"#,
        ] {
            apply(text, true, &mut counter, &mut moved);
        }
        let expected = Count {
            bytes: 2_000,
            seconds: 2.0,
        };
        assert_eq!((moved.now, moved.rtt), (expected, Some(50)));
    }
}
