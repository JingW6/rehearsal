//! `rehearsal answer` (package 4.6, Build 2): the check-in questions waiting for you, and
//! your answer to one. Each calls the running server's route, starting the server first
//! if none runs.
//!
//! - `answer [--json]`: every open check-in question, with its fixed answers.
//! - `answer <check-in> <answer> [--json]`: answer one with one of its fixed answers. It
//!   is stored as an observed event from "you, in the app"; an answer about a forecast
//!   settles it. Left unanswered for 3 days, the forecast goes void, "unanswered".
//!
//! Nothing here sends anything to anyone.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::{Command as Process, ExitCode, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use server::ServerFile;
use server::client;
use server::commands::{Command, CommandModule, Context};

pub fn module() -> CommandModule {
    CommandModule {
        name: "check-ins",
        commands: vec![Command {
            name: "answer",
            about: "answer [<check-in> <answer>] [--json]: the check-in questions waiting for you, or your answer to one",
            hidden: false,
            run: answer,
        }],
    }
}

const USAGE: &str = "rehearsal answer [--json]
       rehearsal answer <check-in> <answer> [--json]";

/// The running server, started if none runs.
fn server(ctx: &Context) -> Result<ServerFile, String> {
    if let Some(file) = client::running_server(&ctx.data) {
        return Ok(file);
    }
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let up = Process::new(exe)
        .arg("--data")
        .arg(&ctx.data)
        .arg("up")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("the server could not be started: {e}"))?;
    if !up.status.success() {
        return Err(String::from_utf8_lossy(&up.stderr).trim().to_owned());
    }
    client::running_server(&ctx.data).ok_or_else(|| "the server started but does not answer".into())
}

/// One request to the server with a JSON body, or none when `body` is null. Returns the
/// status and the reply's JSON. A GET carries no body: the server answers it without
/// reading one, and a body it never read would make the connection close with a reset.
fn call(file: &ServerFile, method: &str, path: &str, body: &Value) -> io::Result<(u16, Value)> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}",
        port = file.port,
        token = file.token,
        len = body.len(),
    );
    stream.write_all(request.as_bytes())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "not an HTTP reply");
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(bad)?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(bad)?;
    let json = serde_json::from_slice(&raw[split + 4..]).unwrap_or(Value::Null);
    Ok((status, json))
}

/// Call a route and print its error if it refused. `Ok` carries the reply.
fn route(ctx: &Context, method: &str, path: &str, body: &Value) -> Result<Value, ExitCode> {
    let file = server(ctx).map_err(|why| {
        eprintln!("rehearsal answer: {why}");
        ExitCode::FAILURE
    })?;
    match call(&file, method, path, body) {
        Ok((200, json)) => Ok(json),
        Ok((_, json)) => {
            let why = json["error"].as_str().unwrap_or("the server refused it");
            eprintln!("rehearsal answer: {why}");
            Err(ExitCode::FAILURE)
        }
        Err(e) => {
            eprintln!("rehearsal answer: the server did not answer: {e}");
            Err(ExitCode::FAILURE)
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: {USAGE}");
    ExitCode::from(2)
}

fn answers(c: &Value) -> String {
    c["question"]["answers"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .unwrap_or_default()
}

fn answer(ctx: &Context, args: &[String]) -> ExitCode {
    let as_json = args.iter().any(|a| a == "--json");
    let rest: Vec<&String> = args.iter().filter(|a| *a != "--json").collect();
    match rest.as_slice() {
        [] => questions(ctx, as_json),
        [id, given] => {
            let path = format!("/checkins/{id}/answer");
            match route(ctx, "POST", &path, &json!({ "answer": given })) {
                Ok(c) if as_json => {
                    println!("{c}");
                    ExitCode::SUCCESS
                }
                Ok(c) => {
                    println!(
                        "Answered {}: {}. Stored as your answer, from \"you, in the app\".",
                        c["id"].as_str().unwrap_or_default(),
                        c["answer"].as_str().unwrap_or_default()
                    );
                    if let Some(f) = c["question"]["forecast"].as_str() {
                        println!("It settles forecast {f}.");
                    }
                    ExitCode::SUCCESS
                }
                Err(code) => code,
            }
        }
        _ => usage(),
    }
}

/// Every open check-in question.
fn questions(ctx: &Context, as_json: bool) -> ExitCode {
    let board = match route(ctx, "GET", "/delivery", &Value::Null) {
        Ok(b) => b,
        Err(code) => return code,
    };
    let open: Vec<&Value> = board["check_ins"]
        .as_array()
        .map(|all| all.iter().filter(|c| !c["question"].is_null()).collect())
        .unwrap_or_default();
    if as_json {
        println!("{}", json!({ "questions": open }));
        return ExitCode::SUCCESS;
    }
    if open.is_empty() {
        println!("No check-in question is waiting for you.");
        return ExitCode::SUCCESS;
    }
    for c in open {
        println!(
            "{}  {}",
            c["id"].as_str().unwrap_or_default(),
            c["question"]["text"].as_str().unwrap_or_default()
        );
        println!(
            "    answers: {}   unanswered, it goes void at {}",
            answers(c),
            c["question"]["voids_at"].as_str().unwrap_or_default()
        );
    }
    println!("Answer with: rehearsal answer <check-in> <answer>");
    ExitCode::SUCCESS
}
