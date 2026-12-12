//! `rehearsal rehearse` (package 4.3, Build 10): practise the conversation with one
//! person, one turn at a time. It calls the running server's `/rehearse` routes, starting
//! the server first if none runs; the route syncs first when the last sync is over 30
//! minutes old.
//!
//! - `rehearse <person> ["<draft>"] [--situation <id> --choice <choice>] [--email]`:
//!   start, and play the first turn if a draft is given.
//! - `rehearse --continue <rehearsal> "<draft>" [--email]`: the next turn.
//! - `rehearse --show <rehearsal> [--turn <n>]`: the rehearsal, or one saved turn.
//! - `rehearse --fork <rehearsal> --from <n> ["<draft>"]`: fork from a turn.
//! - `rehearse --vary <rehearsal> date_range|plan_first|email|brief_first [--turn <n>]`:
//!   the draft rewritten; nothing is recorded.
//! - `rehearse --resample <rehearsal> [--turn <n>]`: re-run 20 samples, only through a
//!   current pass.
//! - `rehearse --take <rehearsal>`: "I'm taking this", handed to 4.2's take.
//! - `rehearse --plan <rehearsal>`: keep the if-then offered after the last turn with the
//!   choice you took, through 4.2's plan.
//! - `rehearse <person> --ask "<question>"`: the "Ask about" tab, the question answered
//!   from the person's card and the records behind it, with the rows it used.
//!
//! For a person limited to a local model the terminal prints the Rehearse screen's link
//! and no text. Every request says it comes from the terminal, so the server answers
//! such a person with the link alone. Nothing here sends anything to anyone.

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
        name: "rehearse",
        commands: vec![Command {
            name: "rehearse",
            about: "rehearse <person> [\"<draft>\"] [--situation <id> --choice <choice>]: practise the conversation, one turn at a time",
            hidden: false,
            run: rehearse,
        }],
    }
}

const USAGE: &str = "rehearsal rehearse <person> [\"<draft>\"] [--situation <id> --choice <choice>] [--email] [--json]
       rehearsal rehearse --continue <rehearsal> \"<draft>\" [--email] [--json]
       rehearsal rehearse --show <rehearsal> [--turn <n>] [--json]
       rehearsal rehearse --fork <rehearsal> --from <n> [\"<draft>\"] [--json]
       rehearsal rehearse --vary <rehearsal> date_range|plan_first|email|brief_first [--turn <n>] [--json]
       rehearsal rehearse --resample <rehearsal> [--turn <n>] [--json]
       rehearsal rehearse --take <rehearsal> [--json]
       rehearsal rehearse --plan <rehearsal> [--json]
       rehearsal rehearse <person> --ask \"<question>\" [--json]";

/// A turn waits for twenty persona replies, and a sync may come first.
const WAIT: Duration = Duration::from_secs(300);

/// What was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    Start {
        person: String,
        draft: Option<String>,
        situation: Option<String>,
        choice: Option<String>,
        email: bool,
    },
    Continue {
        id: String,
        draft: String,
        email: bool,
    },
    Show {
        id: String,
        turn: Option<u32>,
    },
    Fork {
        id: String,
        from: u32,
        draft: Option<String>,
    },
    Vary {
        id: String,
        variation: String,
        turn: Option<u32>,
    },
    Resample {
        id: String,
        turn: Option<u32>,
    },
    Take {
        id: String,
    },
    Plan {
        id: String,
    },
    About {
        person: String,
        question: String,
    },
}

/// The arguments, sorted: flags with their values, and the words left over.
#[derive(Default)]
struct Args {
    json: bool,
    email: bool,
    action: Option<(String, String)>,
    situation: Option<String>,
    choice: Option<String>,
    from: Option<u32>,
    turn: Option<u32>,
    ask: Option<String>,
    words: Vec<String>,
}

fn number(flag: &str, v: Option<&String>) -> Result<u32, String> {
    v.and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("{flag} needs a turn number"))
}

fn sort(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => out.json = true,
            "--email" => out.email = true,
            "--situation" => {
                out.situation = Some(it.next().ok_or("--situation needs an id")?.clone());
            }
            "--choice" => out.choice = Some(it.next().ok_or("--choice needs a choice")?.clone()),
            "--from" => out.from = Some(number("--from", it.next())?),
            "--turn" => out.turn = Some(number("--turn", it.next())?),
            "--ask" => out.ask = Some(it.next().ok_or("--ask needs a question")?.clone()),
            flag @ ("--continue" | "--show" | "--fork" | "--vary" | "--resample" | "--take"
            | "--plan") => {
                if out.action.is_some() {
                    return Err("one of --continue, --show, --fork, --vary, --resample, --take and --plan at a time".into());
                }
                let id = it.next().ok_or(format!("{flag} needs a rehearsal"))?;
                out.action = Some((flag.to_owned(), id.clone()));
            }
            flag if flag.starts_with("--") => return Err(format!("unknown flag {flag}")),
            word => out.words.push(word.to_owned()),
        }
    }
    Ok(out)
}

fn parse(args: &[String]) -> Result<(Asked, bool), String> {
    let a = sort(args)?;
    let one_word = |what: &str| -> Result<Option<String>, String> {
        match a.words.as_slice() {
            [] => Ok(None),
            [w] => Ok(Some(w.clone())),
            _ => Err(format!("{what} goes in one quoted argument")),
        }
    };
    let none_of = |flags: &[(&str, bool)]| -> Result<(), String> {
        match flags.iter().find(|(_, set)| *set) {
            Some((flag, _)) => Err(format!("{flag} does not go with this")),
            None => Ok(()),
        }
    };
    let starting = [
        ("--situation", a.situation.is_some()),
        ("--choice", a.choice.is_some()),
    ];
    if let Some(question) = &a.ask {
        if a.action.is_some() {
            return Err("--ask goes with a person, not a rehearsal".into());
        }
        none_of(&starting)?;
        none_of(&[
            ("--from", a.from.is_some()),
            ("--turn", a.turn.is_some()),
            ("--email", a.email),
        ])?;
        let person = match a.words.as_slice() {
            [p] => p.clone(),
            [] => return Err("name the person to ask about".into()),
            _ => return Err("the question goes in one quoted argument after --ask".into()),
        };
        let about = Asked::About {
            person,
            question: question.clone(),
        };
        return Ok((about, a.json));
    }
    let asked = match &a.action {
        None => {
            none_of(&[("--from", a.from.is_some()), ("--turn", a.turn.is_some())])?;
            let (person, rest) = a.words.split_first().ok_or("name the person")?;
            if rest.len() > 1 {
                return Err("the draft goes in one quoted argument".into());
            }
            if a.situation.is_some() != a.choice.is_some() {
                return Err("--situation and --choice go together".into());
            }
            Asked::Start {
                person: person.clone(),
                draft: rest.first().cloned(),
                situation: a.situation.clone(),
                choice: a.choice.clone(),
                email: a.email,
            }
        }
        Some((flag, id)) => {
            none_of(&starting)?;
            let id = id.clone();
            match flag.as_str() {
                "--continue" => {
                    none_of(&[("--from", a.from.is_some()), ("--turn", a.turn.is_some())])?;
                    Asked::Continue {
                        id,
                        draft: one_word("the draft")?.ok_or("--continue needs your draft")?,
                        email: a.email,
                    }
                }
                "--show" => {
                    none_of(&[("--from", a.from.is_some()), ("--email", a.email)])?;
                    one_word("nothing").and_then(|w| match w {
                        None => Ok(()),
                        Some(w) => Err(format!("--show takes no words: {w}")),
                    })?;
                    Asked::Show { id, turn: a.turn }
                }
                "--fork" => {
                    none_of(&[("--turn", a.turn.is_some()), ("--email", a.email)])?;
                    Asked::Fork {
                        id,
                        from: a.from.ok_or("--fork needs --from <n>")?,
                        draft: one_word("the draft")?,
                    }
                }
                "--vary" => {
                    none_of(&[("--from", a.from.is_some()), ("--email", a.email)])?;
                    Asked::Vary {
                        id,
                        variation: one_word("the variation")?
                            .ok_or("--vary needs a variation: date_range, plan_first, email or brief_first")?,
                        turn: a.turn,
                    }
                }
                "--resample" => {
                    none_of(&[("--from", a.from.is_some()), ("--email", a.email)])?;
                    Asked::Resample { id, turn: a.turn }
                }
                "--take" | "--plan" => {
                    none_of(&[
                        ("--from", a.from.is_some()),
                        ("--turn", a.turn.is_some()),
                        ("--email", a.email),
                    ])?;
                    if !a.words.is_empty() {
                        return Err(format!("{flag} takes no words"));
                    }
                    if flag == "--take" {
                        Asked::Take { id }
                    } else {
                        Asked::Plan { id }
                    }
                }
                _ => unreachable!("sorted above"),
            }
        }
    };
    Ok((asked, a.json))
}

fn usage() -> ExitCode {
    eprintln!("usage: {USAGE}");
    ExitCode::from(2)
}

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
fn call(file: &ServerFile, method: &str, path: &str, body: &Value) -> io::Result<(u16, Value)> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(WAIT))?;
    let body = if method == "GET" {
        String::new()
    } else {
        body.to_string()
    };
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
fn route(file: &ServerFile, method: &str, path: &str, body: &Value) -> Result<Value, ExitCode> {
    match call(file, method, path, body) {
        Ok((200, json)) => Ok(json),
        Ok((_, json)) => {
            let why = json["error"].as_str().unwrap_or("the server refused it");
            eprintln!("rehearsal rehearse: {why}");
            Err(ExitCode::FAILURE)
        }
        Err(e) => {
            eprintln!("rehearsal rehearse: the server did not answer: {e}");
            Err(ExitCode::FAILURE)
        }
    }
}

fn channel(email: bool) -> &'static str {
    if email { "email" } else { "message" }
}

fn rehearse(ctx: &Context, args: &[String]) -> ExitCode {
    let (asked, json) = match parse(args) {
        Ok(a) => a,
        Err(why) => {
            eprintln!("rehearsal rehearse: {why}");
            return usage();
        }
    };
    let file = match server(ctx) {
        Ok(f) => f,
        Err(why) => {
            eprintln!("rehearsal rehearse: {why}");
            return ExitCode::FAILURE;
        }
    };
    match run(&file, &asked, json) {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

/// The rehearsal as the page shows it, asked from the terminal.
fn shown(file: &ServerFile, id: &str) -> Result<Value, ExitCode> {
    route(
        file,
        "GET",
        &format!("/rehearse/{id}?door=terminal"),
        &json!({}),
    )
}

fn run(file: &ServerFile, asked: &Asked, json: bool) -> Result<(), ExitCode> {
    let door = "terminal";
    let reply = match asked {
        Asked::Start {
            person,
            draft,
            situation,
            choice,
            email,
        } => {
            let mut body = json!({ "person": person, "channel": channel(*email), "door": door });
            if let Some(d) = draft {
                body["draft"] = json!(d);
            }
            if let (Some(s), Some(c)) = (situation, choice) {
                body["situation"] = json!(s);
                body["choice"] = json!(c);
            }
            route(file, "POST", "/rehearse", &body)?
        }
        Asked::Continue { id, draft, email } => route(
            file,
            "POST",
            &format!("/rehearse/{id}/turn"),
            &json!({ "draft": draft, "channel": channel(*email), "door": door }),
        )?,
        Asked::Show { id, turn: None } => shown(file, id)?,
        Asked::Show { id, turn: Some(n) } => route(
            file,
            "GET",
            &format!("/rehearse/{id}/turns/{n}?door=terminal"),
            &json!({}),
        )?,
        Asked::Fork { id, from, draft } => {
            let mut body = json!({ "from": from, "door": door });
            if let Some(d) = draft {
                body["draft"] = json!(d);
            }
            route(file, "POST", &format!("/rehearse/{id}/fork"), &body)?
        }
        Asked::Vary {
            id,
            variation,
            turn,
        } => route(
            file,
            "POST",
            &format!("/rehearse/{id}/vary"),
            &json!({ "variation": variation, "turn": turn, "door": door }),
        )?,
        Asked::Resample { id, turn } => route(
            file,
            "POST",
            &format!("/rehearse/{id}/resample"),
            &json!({ "turn": turn, "door": door }),
        )?,
        Asked::About { person, question } => route(
            file,
            "POST",
            "/rehearse/ask",
            &json!({ "person": person, "question": question, "door": door }),
        )?,
        Asked::Take { id } | Asked::Plan { id } => {
            let r = shown(file, id)?;
            if is_link(&r) {
                r
            } else {
                return hand_to_situations(file, asked, &r, json);
            }
        }
    };
    if json {
        println!("{reply}");
        return Ok(());
    }
    if is_link(&reply) {
        // A local-only person: the link, and no text.
        println!("{}", text(&reply, "link"));
        return Ok(());
    }
    match asked {
        Asked::About { .. } => print_about(&reply),
        Asked::Vary { .. } => print_varied(&reply),
        Asked::Show { turn: Some(_), .. } => print_turn(&reply),
        _ => print_rehearsal(&reply),
    }
    Ok(())
}

fn is_link(v: &Value) -> bool {
    v["local_only"] == true
}

/// "I'm taking this" and the plan, handed to 4.2's routes.
fn hand_to_situations(
    file: &ServerFile,
    asked: &Asked,
    r: &Value,
    json: bool,
) -> Result<(), ExitCode> {
    let fail = |why: &str| {
        eprintln!("rehearsal rehearse: {why}");
        Err(ExitCode::FAILURE)
    };
    let reply = match asked {
        Asked::Take { .. } => {
            let take = &r["take"];
            if !take.is_object() {
                return fail("this rehearsal is not of a situation's choice: nothing to take");
            }
            if take["open"] != true {
                return fail(take["why"].as_str().unwrap_or("nothing is left to take"));
            }
            route(
                file,
                "POST",
                &format!("/situations/{}/take", text(take, "situation")),
                &json!({ "choice": take["choice"] }),
            )?
        }
        _ => {
            let plan = &r["plan"];
            if !plan.is_object() {
                return fail("no if-then is offered: rehearse a situation's choice first");
            }
            // 4.2 keeps a plan only with the choice you took.
            if r["forecasts"]["state"] != "committed" {
                let id = text(r, "rehearsal");
                return fail(&format!(
                    "a plan is kept with the choice you took: rehearsal rehearse --take {id} first"
                ));
            }
            route(
                file,
                "POST",
                &format!("/situations/{}/plan", text(plan, "situation")),
                &json!({ "cue": plan["cue"], "ask": plan["ask"], "expires": plan["expires"] }),
            )?
        }
    };
    if json {
        println!("{reply}");
        return Ok(());
    }
    match asked {
        Asked::Take { .. } => {
            let s = &reply["situation"];
            let committed = s["committed"].as_array().map_or(0, Vec::len);
            println!(
                "Taken: {}, for {}. Its forecasts committed: {committed}.",
                text(&s["taken"], "choice"),
                text(s, "id")
            );
        }
        _ => println!(
            "Plan kept with {}: {}",
            text(&reply, "situation"),
            text(&reply, "ask")
        ),
    }
    Ok(())
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn print_rehearsal(r: &Value) {
    let id = text(r, "rehearsal");
    let person = text(r, "person");
    if r["synced"] == true {
        println!("Synced first: the last sync was over 30 minutes old.");
    }
    match text(r, "mode") {
        "simulated" => println!(
            "Rehearsing with {person}: simulated replies ({}).",
            text(r, "why")
        ),
        _ => println!(
            "Rehearsing with {person}: practice. No simulated reply is shown: {}.",
            text(r, "why")
        ),
    }
    if let Some(from) = r["forked_from"].as_str() {
        println!("Forked from {from} at turn {}.", r["forked_at"]);
    }
    for t in r["turns"].as_array().into_iter().flatten() {
        print_turn(t);
    }
    let turns = r["turns"].as_array().map_or(0, Vec::len);
    println!();
    if turns > 0 {
        let names: Vec<&str> = r["variations"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| text(v, "variation"))
            .collect();
        println!(
            "Try a variation: rehearsal rehearse --vary {id} {}",
            names.join("|")
        );
        if r["resample"]["allowed"] == true {
            println!("Re-run 20 samples: rehearsal rehearse --resample {id}");
        }
    }
    if let Some(plan) = r["plan"].as_object() {
        println!(
            "If-then: {} ({})",
            plan["text"].as_str().unwrap_or(""),
            plan["basis"].as_str().unwrap_or("")
        );
        if r["forecasts"]["state"] == "committed" {
            println!("Keep it with the choice you took: rehearsal rehearse --plan {id}");
        } else {
            println!("Keep it once you take the choice: rehearsal rehearse --plan {id}");
        }
    }
    if r["take"]["open"] == true {
        println!("I'm taking this: rehearsal rehearse --take {id}");
    }
    if let Some(state) = r["forecasts"]["state"].as_str() {
        match r["forecasts"]["reason"].as_str() {
            Some(reason) => println!("Its forecasts: {state}, {reason}."),
            None => println!("Its forecasts: {state}."),
        }
    }
    println!("This rehearsal commits {}", text(r, "commits"));
    println!("Next turn: rehearsal rehearse --continue {id} \"<draft>\"");
}

/// The "Ask about" answer: the app's words, the rows it used and the records behind them.
fn print_about(a: &Value) {
    if a["synced"] == true {
        println!("Synced first: the last sync was over 30 minutes old.");
    }
    println!("{}", text(a, "answer"));
    for row in a["rows"].as_array().into_iter().flatten() {
        println!("  {}", text(row, "line"));
        for s in row["records"].as_array().into_iter().flatten() {
            print_said(s);
        }
    }
    let words = a["words"].as_array().cloned().unwrap_or_default();
    if !words.is_empty() {
        println!("  In {}'s own words:", text(a, "person"));
        for s in &words {
            print_said(s);
        }
    }
    println!("Read from: {}", text(a, "basis"));
}

/// A record an answer cites: its day, source and author, and its words when stored.
fn print_said(s: &Value) {
    let at = text(s, "at");
    let day = at.get(..10).unwrap_or(at);
    match s["text"].as_str() {
        Some(words) => println!(
            "    {day} · {} · {}: “{words}”",
            text(s, "source"),
            text(s, "from")
        ),
        None => println!("    {day} · record {}", text(s, "record")),
    }
}

fn print_turn(t: &Value) {
    println!();
    println!(
        "Turn {} ({}): {}",
        t["n"],
        text(t, "channel"),
        text(t, "draft")
    );
    let notes = t["notes"].as_array().cloned().unwrap_or_default();
    if notes.is_empty() {
        println!("  Notes: none on this draft.");
    }
    for n in &notes {
        println!("  Note: {}", text(n, "note"));
    }
    let timing = &t["timing"];
    match text(timing, "expect") {
        "reply" => println!(
            "  Timing: a reply within {}, after {} ({}).",
            text(timing, "within"),
            text(timing, "delay"),
            text(timing, "basis")
        ),
        "silence" => println!(
            "  Timing: silence is more likely than a reply within {} ({}).",
            text(timing, "within"),
            text(timing, "basis")
        ),
        _ => println!("  Timing: {}.", text(timing, "basis")),
    }
    let reply = &t["reply"];
    match text(reply, "behavioural") {
        "shown" => {
            let p = &reply["predictions"];
            if let Some(s) = p["shown"].as_object() {
                println!(
                    "  Simulated reply, {} of {}: \"{}\" ({}).",
                    s["sample"],
                    p["samples"],
                    s["says"].as_str().unwrap_or(""),
                    s["means"].as_str().unwrap_or("")
                );
            }
            let spread: Vec<String> = p["spread"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| format!("{} {}", text(c, "means"), c["count"]))
                .collect();
            println!(
                "  Spread of {} by stance: {}.",
                p["samples"],
                spread.join(", ")
            );
            if p["failed"].as_u64().is_some_and(|f| f > 0) {
                println!("  Failed samples: {}.", p["failed"]);
            }
        }
        _ => println!("  No simulated reply: {}.", text(reply, "why")),
    }
}

fn print_varied(v: &Value) {
    println!("{} ({}):", text(v, "variation"), text(v, "channel"));
    println!("{}", text(v, "draft"));
    if let Some(note) = v["note"].as_str() {
        println!("{note}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn words_and_flags_become_the_ask() {
        assert_eq!(
            parse(&args(&["ann", "Can we move the date?", "--email"])),
            Ok((
                Asked::Start {
                    person: "ann".into(),
                    draft: Some("Can we move the date?".into()),
                    situation: None,
                    choice: None,
                    email: true,
                },
                false
            ))
        );
        assert_eq!(
            parse(&args(&[
                "--fork",
                "reh-1",
                "--from",
                "2",
                "Other words",
                "--json"
            ])),
            Ok((
                Asked::Fork {
                    id: "reh-1".into(),
                    from: 2,
                    draft: Some("Other words".into()),
                },
                true
            ))
        );
        assert_eq!(
            parse(&args(&["--vary", "reh-1", "email"])).unwrap().0,
            Asked::Vary {
                id: "reh-1".into(),
                variation: "email".into(),
                turn: None,
            }
        );
        assert_eq!(
            parse(&args(&["ann", "--ask", "Does she give dates?"])),
            Ok((
                Asked::About {
                    person: "ann".into(),
                    question: "Does she give dates?".into(),
                },
                false
            ))
        );
        for wrong in [
            &["--ask", "Does she give dates?"][..],
            &["ann", "--ask", "Does she?", "--email"],
            &["--show", "reh-1", "--ask", "Does she?"],
            &["ann", "--ask"],
            &["ann", "one", "two"],
            &["ann", "--situation", "sit-1"],
            &["--fork", "reh-1"],
            &["--continue", "reh-1"],
            &["--take", "reh-1", "--turn", "2"],
            &["--show", "reh-1", "--resample", "reh-1"],
            &[],
        ] {
            assert!(parse(&args(wrong)).is_err(), "{wrong:?}");
        }
    }
}
