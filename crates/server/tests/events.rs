//! Builds 4: the HTTP skeleton and the event stream. The stream sends what changes as
//! server-sent events: a scheduled job that ran, and settings read again.

mod support;

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use kernel::nouns::Span;
use schedule::{JobModule, JobSpec, Stage, cadence};
use server::{ServerFile, folder};
use support::*;

/// An open event stream.
struct Stream(BufReader<TcpStream>);

impl Stream {
    fn open(file: &ServerFile) -> Stream {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(
            s,
            "GET /events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n\r\n",
            file.port, file.token
        )
        .unwrap();
        let mut reader = BufReader::new(s);
        let mut status = String::new();
        reader.read_line(&mut status).unwrap();
        assert!(status.starts_with("HTTP/1.1 200"), "{status}");
        Stream(reader)
    }

    /// The next event's name and data. Chunk sizes and keep-alive comments are skipped.
    fn next(&mut self) -> (String, serde_json::Value) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut name = None;
        loop {
            assert!(Instant::now() < deadline, "no event within five seconds");
            let mut line = String::new();
            self.0.read_line(&mut line).unwrap();
            let line = line.trim_end();
            if let Some(n) = line.strip_prefix("event: ") {
                name = Some(n.to_owned());
            } else if let Some(d) = line.strip_prefix("data: ") {
                return (
                    name.take().expect("a named event"),
                    serde_json::from_str(d).unwrap(),
                );
            }
        }
    }
}

#[test]
fn the_event_stream_greets_then_reports_jobs_and_settings_as_they_change() {
    let root = folder("events");
    let clock = clock();
    let job = JobModule {
        name: "test",
        jobs: vec![JobSpec {
            name: "tidy",
            every: cadence::DAILY,
            stage: Stage::Upkeep,
            run: |_| Ok(()),
        }],
    };
    let running = start(options(&root, &clock).jobs(vec![job]));
    let file = running.info().clone();
    // The job is new, so it is due at start; the next run is a day on.
    eventually("the first run is recorded", || {
        status(&file)["schedule"][0]["last_run_at"].is_string()
    });

    let mut stream = Stream::open(&file);
    let (name, data) = stream.next();
    assert_eq!(name, "hello");
    assert_eq!(data["version"], VERSION);

    clock.advance(Span(86_400));
    let (name, data) = stream.next();
    assert_eq!(name, "job");
    assert_eq!(data["name"], "tidy");
    assert_eq!(data["outcome"], "done");

    server::settings::set(&root, "advisor.daily_limit", "5").unwrap();
    let (name, data) = stream.next();
    assert_eq!(name, "settings");
    assert_eq!(data["error"], serde_json::Value::Null);

    std::fs::write(
        root.join(folder::SETTINGS_FILE),
        "[advisor]\ndaily_limt = 4\n",
    )
    .unwrap();
    let (name, data) = stream.next();
    assert_eq!(name, "settings");
    assert!(
        data["error"]
            .as_str()
            .unwrap()
            .contains("advisor.daily_limt"),
        "{data}"
    );

    // The stream ends when the server stops, so stopping does not wait on it.
    running.stop();
}
