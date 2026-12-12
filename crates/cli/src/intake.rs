//! #23, builds 2 and 10. The server alone reads the card or decides access.
use anyhow::{Context as _, Result, ensure};
use intake::{Mode, questions};
use serde_json::{Value, json};
use server::{
    client,
    commands::{Command, CommandModule, Context},
};
use std::{
    io::{self, Write},
    process::{Command as Process, ExitCode, Stdio},
    time::Duration,
};

pub fn module() -> CommandModule {
    CommandModule {
        name: "intake",
        commands: vec![
            Command {
                name: "intake",
                about: "intake [list | confirm <id> | ignore <id>]   Describe a kind, entity or link",
                hidden: false,
                run: |ctx, args| finish(interview(ctx, args)),
            },
            Command {
                name: "context",
                about: "context <entity>   Read an Entity card or open its local link",
                hidden: false,
                run: |ctx, args| finish(context(ctx, args)),
            },
        ],
    }
}

fn finish(r: Result<()>) -> ExitCode {
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rehearsal: {e}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn post(ctx: &Context, path: &str, body: Value) -> Result<Value> {
    if client::running_server(&ctx.data).is_none() {
        let up = Process::new(std::env::current_exe()?)
            .arg("--data")
            .arg(&ctx.data)
            .arg("up")
            .stdin(Stdio::null())
            .output()?;
        ensure!(
            up.status.success(),
            "{}",
            String::from_utf8_lossy(&up.stderr)
        );
    }
    let file = client::running_server(&ctx.data).context("The server did not answer")?;
    let response = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .post(format!("http://127.0.0.1:{}{path}", file.port))
        .bearer_auth(file.token)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()?;
    let ok = response.status().is_success();
    let data: Value = serde_json::from_slice(&response.bytes()?)?;
    ensure!(
        ok,
        "{}",
        data["error"].as_str().unwrap_or("Request refused")
    );
    Ok(data)
}

fn context(ctx: &Context, args: &[String]) -> Result<()> {
    ensure!(!args.is_empty(), "usage: rehearsal context <entity>");
    let text = post(ctx, "/context", json!({"entity":args.join(" ")}))?;
    println!("{}", text.as_str().context("Missing card")?);
    Ok(())
}

fn ask(question: &str) -> Result<String> {
    print!("{question} ");
    io::stdout().flush()?;
    let mut line = String::new();
    ensure!(
        io::stdin().read_line(&mut line)? > 0,
        "Input ended before confirmation"
    );
    Ok(line.trim().into())
}

fn interview(ctx: &Context, args: &[String]) -> Result<()> {
    let call = |v| post(ctx, "/intake", v);
    match args {
        [cmd] if cmd == "list" => {
            let drafts = call(json!({"action":"list"}))?;
            for d in drafts.as_array().context("Missing drafts")? {
                println!(
                    "{}  {}  {}",
                    d["id"].as_str().unwrap_or_default(),
                    d["input"]["name"].as_str().unwrap_or_default(),
                    d["input"]["sentence"].as_str().unwrap_or_default()
                );
            }
            return Ok(());
        }
        [cmd, id] if matches!(cmd.as_str(), "confirm" | "ignore") => {
            call(json!({"action":cmd,"id":id}))?;
            return Ok(());
        }
        [] => {}
        _ => anyhow::bail!("usage: rehearsal intake [list | confirm <id> | ignore <id>]"),
    }
    let sentence = ask("Describe it in one sentence.")?;
    let mode: Mode = serde_json::from_value(
        ask("What are you adding? (thing, kind, number, person or link)")?
            .to_lowercase()
            .into(),
    )?;
    ensure!(mode != Mode::Record, "Choose an interview type");
    let name = ask("Name?")?;
    let kind = match mode {
        Mode::Person => "person".into(),
        Mode::Kind => name.clone(),
        Mode::Link => String::new(),
        _ => ask("What kind is it?")?,
    };
    let (from, to) = if mode == Mode::Link {
        (ask("From entity id?")?, ask("To entity id?")?)
    } else {
        Default::default()
    };
    let answers = questions(mode)
        .iter()
        .map(|q| ask(q))
        .collect::<Result<Vec<_>>>()?;
    let input = json!({"sentence":sentence,"mode":mode,"name":name,"kind":kind,"answers":answers,"from":from,"to":to});
    let d = call(json!({"action":"draft","input":input}))?;
    println!("Draft · {name} · {kind} · assumed\n{sentence}");
    for (q, a) in questions(mode).iter().zip(answers) {
        println!("{q}  {a}");
    }
    if mode == Mode::Number {
        println!("The stated range will be stored a little wider.")
    }
    match ask("Confirm? (yes, ignore or keep as draft)")?
        .to_lowercase()
        .as_str()
    {
        "yes" | "y" => {
            call(json!({"action":"confirm","id":d["id"]}))?;
            println!("Confirmed {name}.");
        }
        "ignore" => {
            call(json!({"action":"ignore","id":d["id"]}))?;
        }
        _ => println!("Draft kept. Use rehearsal intake list to review it."),
    }
    Ok(())
}
