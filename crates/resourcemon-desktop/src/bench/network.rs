//! How fast this connection is: the providers to measure it with, and the test with Cloudflare's public endpoints.

use std::{
    io::{self, Read},
    time::{Duration, Instant},
};

use ureq::{Agent, SendBody};

use super::{End, Plot, Progress, Series, median, mlab};
use crate::http;
use crate::{lang::tr, tf};

const HOST: &str = "https://speed.cloudflare.com";
const SIZES: [usize; 4] = [100_000, 1_000_000, 10_000_000, 25_000_000];
/// One direction ends when a request took this long, or when this much time is over.
const LONG_ENOUGH: f64 = 0.75;
const PHASE: f64 = 8.0;
const LIMIT: Duration = Duration::from_secs(13);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    MLab,
    Cloudflare,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::MLab, Self::Cloudflare];

    pub fn name(self) -> &'static str {
        match self {
            Self::MLab => tr("Automatic (M-Lab)"),
            Self::Cloudflare => "Cloudflare",
        }
    }

    pub fn about(self) -> String {
        match self {
            Self::MLab => format!(
                "{} {}",
                tr(
                    "M-Lab streams data over one secure WebSocket per direction for up to about 10 seconds. The chart \
                     shows the rate over each sampling interval."
                ),
                tr("On a fast connection, a run can use more than 1 GB.")
            ),
            Self::Cloudflare => format!(
                "{} {}",
                tr(
                    "Cloudflare times a series of increasingly large HTTPS requests. The chart shows one point per \
                     request. Fast connections can finish in a few seconds."
                ),
                tr("A run can use up to 145 MB.")
            ),
        }
    }

    /// What the user must agree to first.
    pub fn consent(self) -> &'static str {
        match self {
            Self::MLab => tr(
                "I agree that M-Lab will collect and publish my public IP address and test results.",
            ),
            Self::Cloudflare => {
                tr("I agree to share my IP address and test traffic with Cloudflare.")
            }
        }
    }

    /// Names and addresses.
    pub fn policies(self) -> [(&'static str, &'static str); 2] {
        match self {
            Self::MLab => [
                (
                    tr("M-Lab Privacy Policy"),
                    "https://www.measurementlab.net/privacy/",
                ),
                (
                    tr("M-Lab Acceptable Use Policy"),
                    "https://www.measurementlab.net/aup/",
                ),
            ],
            Self::Cloudflare => [
                (
                    tr("Cloudflare Privacy Policy"),
                    "https://www.cloudflare.com/privacypolicy/",
                ),
                (
                    tr("Cloudflare Terms of Use"),
                    "https://www.cloudflare.com/website-terms/",
                ),
            ],
        }
    }

    /// The name of its latency, because each measures another one.
    pub fn latency(self) -> &'static str {
        match self {
            Self::MLab => tr("TCP latency"),
            Self::Cloudflare => tr("HTTP latency"),
        }
    }
}

/// Shows an empty chart and which server it is.
pub fn begin(progress: &Progress, server: &str) {
    progress.update(|findings| {
        findings.plots = vec![speeds(Vec::new())];
        let server = (tr("Tested against").into(), server.into());
        findings.lines.push(server);
    });
}

/// Starts the line of a direction in the chart and among the results.
pub fn direction(progress: &Progress, upload: bool) {
    let name = if upload { tr("Upload") } else { tr("Download") };
    progress.update(|findings| {
        findings.step = name.into();
        findings.plots[0].series.push(series(upload));
        findings.lines.push((name.into(), "–".into()));
    });
}

/// Adds a speed to the chart, and shows the `result` until now.
pub fn point(progress: &Progress, seconds: f64, speed: f64, result: f64) {
    progress.update(|findings| {
        if let Some(series) = findings.plots[0].series.last_mut() {
            if series.points.is_empty() {
                series.points.push([0.0, speed]);
            }
            series.points.push([seconds, speed]);
        }
        if let Some((_, text)) = findings.lines.last_mut() {
            *text = format!("{result:.1} Mbit/s");
        }
    });
}

pub fn speeds(series: Vec<Series>) -> Plot {
    Plot::new(tr("Speed"), "Mbit/s", "s", series)
}

/// Its place in the chart palette, and whether its line is dashed.
pub fn series(upload: bool) -> Series {
    if upload {
        Series::new(tr("Upload"), 5, true)
    } else {
        Series::new(tr("Download"), 4, false)
    }
}

pub fn run(progress: &Progress, provider: Provider) -> Result<(), End> {
    progress.update(|findings| {
        let name = (tr("Provider").into(), provider.name().into());
        findings.lines.push(name);
    });
    match provider {
        Provider::MLab => mlab::run(progress),
        Provider::Cloudflare => measure(progress, HOST, &http::agent(LIMIT)),
    }
}

fn measure(progress: &Progress, host: &str, agent: &Agent) -> Result<(), End> {
    begin(progress, host.trim_start_matches("https://"));
    let name = tr("HTTP latency");
    progress.update(|findings| findings.step = name.into());
    let request = |bytes, upload| request(progress, agent, host, bytes, upload);
    // The first one also sets the connection up.
    request(0, false)?;
    let mut waits = Vec::new();
    for _ in 0..3 {
        waits.push(request(0, false)? * 1_000.0);
    }
    let latency = (name.to_owned(), format!("{:.0} ms", median(&waits)));
    progress.update(|findings| findings.lines.push(latency));
    let mut moved = 0;
    for upload in [false, true] {
        direction(progress, upload);
        let started = Instant::now();
        'sizes: for size in SIZES {
            let mut seconds = 0.0;
            for done in 1..=2_usize {
                let took = request(size, upload)?;
                moved += size;
                seconds += took;
                let speed = |bytes: usize, seconds: f64| bytes as f64 * 8.0 / seconds / 1e6;
                let now = started.elapsed().as_secs_f64();
                // The result is of the largest size, because small ones mostly wait.
                point(
                    progress,
                    now,
                    speed(size, took),
                    speed(done * size, seconds),
                );
                if took >= LONG_ENOUGH || now >= PHASE {
                    break 'sizes;
                }
            }
        }
    }
    let moved = format!("{:.1} MB", moved as f64 / 1e6);
    progress.update(|findings| findings.lines.push((tr("Data used").into(), moved)));
    Ok(())
}

/// Seconds until all of it was there.
fn request(
    progress: &Progress,
    agent: &Agent,
    host: &str,
    bytes: usize,
    upload: bool,
) -> Result<f64, End> {
    progress.check()?;
    let started = Instant::now();
    let failed = |error: ureq::Error| {
        if progress.stopped() {
            End::Stopped
        } else {
            End::Failed(tf!("The speed test server did not answer: {error}.", error))
        }
    };
    let (mut response, expected) = if upload {
        let mut body = Zeros {
            left: bytes,
            progress,
        };
        let request = agent
            .post(format!("{host}/__up?bytes={bytes}"))
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", bytes.to_string());
        let response = request.send(SendBody::from_reader(&mut body));
        (response.map_err(failed)?, None)
    } else {
        let request = agent
            .get(format!("{host}/__down?bytes={bytes}"))
            .header("Cache-Control", "no-cache, no-store");
        (request.call().map_err(failed)?, Some(bytes as u64))
    };
    let limit = expected.unwrap_or(4 << 10) + 1;
    let mut answer = response.body_mut().as_reader().take(limit);
    let (mut buffer, mut received) = (vec![0; 64 << 10], 0);
    loop {
        progress.check()?;
        match answer.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => received += count as u64,
            Err(error) => return Err(failed(error.into())),
        }
    }
    if expected.is_some_and(|expected| expected != received) || received == limit {
        let text = tr("The speed test server sent something else than it was asked for.");
        return Err(End::Failed(text.into()));
    }
    Ok(started.elapsed().as_secs_f64().max(1e-6))
}

/// What is sent. Ends early when the user stops the test.
struct Zeros<'a> {
    left: usize,
    progress: &'a Progress,
}

impl Read for Zeros<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.progress.stopped() {
            return Err(io::Error::other("stopped"));
        }
        let count = buffer.len().min(self.left);
        buffer[..count].fill(0);
        self.left -= count;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    use super::*;

    /// A server on this computer that answers like the real one, or with `wrong` more bytes than asked for.
    fn server(wrong: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut first = String::new();
                while stream.read_line(&mut first).is_ok_and(|count| count > 0) {
                    let mut line = String::new();
                    while line != "\r\n" {
                        line.clear();
                        stream.read_line(&mut line).unwrap();
                    }
                    let (_, bytes) = first.split_once("bytes=").unwrap();
                    let bytes: usize = bytes.split(' ').next().unwrap().parse().unwrap();
                    let answer = if first.starts_with("POST") {
                        let mut body = (&mut stream).take(bytes as u64);
                        io::copy(&mut body, &mut io::sink()).unwrap();
                        0
                    } else {
                        bytes + wrong
                    };
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {answer}\r\n\r\n");
                    let mut body = head.into_bytes();
                    body.resize(body.len() + answer, 0);
                    if stream.get_mut().write_all(&body).is_err() {
                        break;
                    }
                    first.clear();
                }
            }
        });
        host
    }

    fn plain() -> Agent {
        Agent::config_builder().build().into()
    }

    #[test]
    fn both_directions_are_measured() {
        let progress = Progress::default();
        measure(&progress, &server(0), &plain()).unwrap();
        let findings = progress.findings();
        let names: Vec<&str> = findings.lines.iter().map(|(name, _)| &**name).collect();
        let expected = [
            "Tested against",
            "HTTP latency",
            "Download",
            "Upload",
            "Data used",
        ];
        assert_eq!(names, expected);
        assert!(
            findings.plots[0]
                .series
                .iter()
                .all(|one| one.points.len() > 2)
        );
    }

    #[test]
    fn a_wrong_answer_and_a_stop_end_it() {
        let progress = Progress::default();
        let ended = measure(&progress, &server(1), &plain());
        assert!(matches!(ended, Err(End::Failed(_))));
        progress.stop();
        let ended = measure(&progress, &server(0), &plain());
        assert!(matches!(ended, Err(End::Stopped)));
    }
}
