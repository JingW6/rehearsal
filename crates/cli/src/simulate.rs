//! `rehearsal simulate` (package 4.1, sentences 9, 10 and 12): play choices forward
//! through the running server's `/simulate` routes, starting the server first if none
//! runs. The server syncs first when the last sync is over 30 minutes old. A run set
//! that does not finish within `--wait` seconds keeps running on the server: the command
//! prints its job id and what it shows so far, marked partial, and
//! `rehearsal simulate --job <id>` shows it again. Results are shares of runs.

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
        name: "simulate",
        commands: vec![Command {
            name: "simulate",
            about: "simulate <subject> <choice>… [--wait <s>] [--json] | --job <id> | --resume <id>: play choices forward many times",
            hidden: false,
            run: simulate,
        }],
    }
}

const USAGE: &str = "rehearsal simulate <subject> <choice>... [--situation <text>] \
[--lead <question> <outcome>] [--weight <question>/<outcome>=<weight>]... [--as-of <time>] \
[--horizon <time>] [--wider] [--seed <n>] [--runs <n>] [--max <n>] [--wait <seconds>] [--json]
       rehearsal simulate --job <id> [--json]
       rehearsal simulate --resume <id> [--json]";

/// How long the command waits for a result when `--wait` is not given.
const WAIT_SECS: u64 = 10;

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

/// One request to the server with a JSON body. Returns the status and the reply's JSON.
fn call(
    file: &ServerFile,
    method: &str,
    path: &str,
    body: Option<&Value>,
    wait: Duration,
) -> io::Result<(u16, Value)> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(wait))?;
    let body = body.map(ToString::to_string).unwrap_or_default();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n",
        port = file.port,
        token = file.token,
        len = body.len(),
    )?;
    stream.write_all(body.as_bytes())?;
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
fn route(
    ctx: &Context,
    method: &str,
    path: &str,
    body: Option<&Value>,
    wait: Duration,
) -> Result<Value, ExitCode> {
    let file = server(ctx).map_err(|why| {
        eprintln!("rehearsal simulate: {why}");
        ExitCode::FAILURE
    })?;
    match call(&file, method, path, body, wait) {
        Ok((200, json)) => Ok(json),
        Ok((_, json)) => {
            let why = json["error"].as_str().unwrap_or("the server refused it");
            eprintln!("rehearsal simulate: {why}");
            Err(ExitCode::FAILURE)
        }
        Err(e) => {
            eprintln!("rehearsal simulate: the server did not answer: {e}");
            Err(ExitCode::FAILURE)
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: {USAGE}");
    ExitCode::from(2)
}

/// What the command line asks.
#[derive(Debug, Default)]
struct Asked {
    positional: Vec<String>,
    body: serde_json::Map<String, Value>,
    weights: serde_json::Map<String, Value>,
    first: Option<u64>,
    max: Option<u64>,
    wait: Option<u64>,
    job: Option<String>,
    resume: Option<String>,
    json: bool,
}

fn parse(args: &[String]) -> Result<Asked, String> {
    let mut a = Asked::default();
    let mut it = args.iter();
    let value = |it: &mut std::slice::Iter<'_, String>, flag: &str| {
        it.next()
            .cloned()
            .ok_or_else(|| format!("{flag} needs a value"))
    };
    let number = |text: String, flag: &str| {
        text.parse::<u64>()
            .map_err(|_| format!("{flag} needs a whole number, not `{text}`"))
    };
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => a.json = true,
            "--wider" => {
                a.body.insert("wider".into(), json!(true));
            }
            "--situation" => {
                a.body
                    .insert("situation".into(), json!(value(&mut it, arg)?));
            }
            "--as-of" => {
                a.body.insert("as_of".into(), json!(value(&mut it, arg)?));
            }
            "--horizon" => {
                a.body.insert("horizon".into(), json!(value(&mut it, arg)?));
            }
            "--seed" => {
                let n = number(value(&mut it, arg)?, arg)?;
                a.body.insert("seed".into(), json!(n));
            }
            "--lead" => {
                let question = value(&mut it, arg)?;
                let outcome = value(&mut it, arg)?;
                a.body.insert(
                    "lead".into(),
                    json!({"question": question, "outcome": outcome}),
                );
            }
            "--weight" => {
                let text = value(&mut it, arg)?;
                let (key, w) = text.split_once('=').ok_or_else(|| {
                    format!("--weight takes <question>/<outcome>=<weight>, not `{text}`")
                })?;
                let w: f64 = w
                    .parse()
                    .map_err(|_| format!("--weight needs a number after =, not `{w}`"))?;
                a.weights.insert(key.to_owned(), json!(w));
            }
            "--runs" => {
                a.first = Some(number(value(&mut it, arg)?, arg)?);
            }
            "--max" => {
                a.max = Some(number(value(&mut it, arg)?, arg)?);
            }
            "--wait" => a.wait = Some(number(value(&mut it, arg)?, arg)?),
            "--job" => a.job = Some(value(&mut it, arg)?),
            "--resume" => a.resume = Some(value(&mut it, arg)?),
            flag if flag.starts_with("--") => return Err(format!("no option {flag}")),
            _ => a.positional.push(arg.clone()),
        }
    }
    Ok(a)
}

/// `rehearsal simulate`.
fn simulate(ctx: &Context, args: &[String]) -> ExitCode {
    let asked = match parse(args) {
        Ok(a) => a,
        Err(why) => {
            eprintln!("rehearsal simulate: {why}");
            return usage();
        }
    };
    let wait_secs = asked.wait.unwrap_or(WAIT_SECS);
    let read_wait = Duration::from_secs(wait_secs + 60 * 60);
    let reply = match (&asked.job, &asked.resume) {
        (Some(job), None) if asked.positional.is_empty() => {
            route(ctx, "GET", &format!("/simulate/{job}"), None, read_wait)
                .map(|shown| json!({"job": job, "shown": shown}))
        }
        (None, Some(job)) if asked.positional.is_empty() => route(
            ctx,
            "POST",
            &format!("/simulate/{job}/resume"),
            Some(&json!({})),
            read_wait,
        )
        .map(|shown| json!({"job": job, "shown": shown})),
        (None, None) if asked.positional.len() >= 2 => {
            let mut body = asked.body.clone();
            body.insert("subject".into(), json!(asked.positional[0]));
            body.insert("choices".into(), json!(asked.positional[1..]));
            if !asked.weights.is_empty() {
                body.insert("weights".into(), Value::Object(asked.weights.clone()));
            }
            if asked.first.is_some() || asked.max.is_some() {
                // Unset, they are the server's 40 and 200, kept in order.
                let first = asked.first.unwrap_or(asked.max.map_or(40, |m| m.min(40)));
                let max = asked.max.unwrap_or(first.max(200));
                body.insert("runs".into(), json!({"first": first, "max": max}));
            }
            body.insert("wait_ms".into(), json!(wait_secs * 1000));
            route(
                ctx,
                "POST",
                "/simulate",
                Some(&Value::Object(body)),
                read_wait,
            )
        }
        _ => return usage(),
    };
    let reply = match reply {
        Ok(r) => r,
        Err(code) => return code,
    };
    if asked.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&reply).expect("JSON prints")
        );
        return ExitCode::SUCCESS;
    }
    print_text(&reply);
    ExitCode::SUCCESS
}

fn print_text(reply: &Value) {
    let shown = &reply["shown"];
    let job = reply["job"].as_str().unwrap_or("?");
    if reply["synced"].is_object() {
        println!("Synced first: the last sync was over 30 minutes ago.");
    }
    let state = shown["state"].as_str().unwrap_or("?");
    if state != "done" {
        println!(
            "Job {job} is {state}. Its shares so far are partial; see it again with `rehearsal simulate --job {job}`."
        );
    } else {
        println!("Job {job}: done.");
    }
    for line in shown["words"].as_array().into_iter().flatten() {
        if let Some(line) = line.as_str() {
            println!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn flags_become_the_ask() {
        let a = parse(&args(
            "maya people/person_send_now people/person_do_nothing --wider --seed 3 --weight q/yes=2 --runs 8 --max 16 --wait 0",
        ))
        .unwrap();
        assert_eq!(a.positional.len(), 3);
        assert_eq!(a.body["wider"], json!(true));
        assert_eq!(a.body["seed"], json!(3));
        assert_eq!(a.weights["q/yes"], json!(2.0));
        assert_eq!((a.first, a.max), (Some(8), Some(16)));
        assert_eq!(a.wait, Some(0));
        assert!(parse(&args("maya --temperature 1")).is_err());
        assert!(parse(&args("maya --weight q/yes")).is_err());
    }
}
