//! The server shell's commands (design §11, "Every command and tool"): `up`, `down`,
//! `status` and `set`, and `serve`, the detached server that `up` starts.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command as Process, ExitCode, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use server::commands::{Command, CommandModule, Context};
use server::settings::{self, SetError};
use server::{Bind, Down, Options, Status, client, folder, status};

use crate::modules;

/// The server shell's command module.
pub fn module() -> CommandModule {
    CommandModule {
        name: "server",
        commands: vec![
            Command {
                name: "up",
                about: "Start the server for this data folder, or print the URL of the one running",
                hidden: false,
                run: up,
            },
            Command {
                name: "down",
                about: "Ask the server to stop, over its own port",
                hidden: false,
                run: down,
            },
            Command {
                name: "status",
                about: "Whether a server runs, its URL and version, the queue and any paused job",
                hidden: false,
                run: show_status,
            },
            Command {
                name: "set",
                about: "set <key> <value>: write one setting to settings.toml",
                hidden: false,
                run: set,
            },
            Command {
                name: "serve",
                about: "The server itself, as `up` starts it",
                hidden: true,
                run: serve,
            },
        ],
    }
}

/// How long `up` waits for a server to be ready, its own or one starting elsewhere.
const READY_WAIT: Duration = Duration::from_secs(60);

/// `rehearsal up`: reuse the server that answers for this folder, or start one, detached.
/// Several at once leave one server: only the process that takes the folder lock serves,
/// and the others print its URL.
fn up(ctx: &Context, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: rehearsal up");
        return ExitCode::from(2);
    }
    let root = &ctx.data;
    let deadline = Instant::now() + READY_WAIT;
    loop {
        if let Some(file) = client::running_server(root) {
            println!("Rehearsal is running at {}", file.url);
            screens_link(&file);
            return ExitCode::SUCCESS;
        }
        if folder::lock_is_free(root) {
            match launch(ctx) {
                Launch::Ready(url) => {
                    println!("Rehearsal is running at {url}");
                    if let Some(file) = folder::read_server_file(root) {
                        screens_link(&file);
                    }
                    return ExitCode::SUCCESS;
                }
                Launch::Held => {}
                Launch::Failed(why) => {
                    eprintln!("rehearsal up: {why}");
                    return ExitCode::FAILURE;
                }
            }
        }
        if Instant::now() > deadline {
            eprintln!(
                "rehearsal up: a server holds the lock on {} but did not answer within {} s",
                root.display(),
                READY_WAIT.as_secs()
            );
            return ExitCode::FAILURE;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// The link that opens the screens in a browser (package 2.4): it carries the token once,
/// and the server swaps it for a cookie and sends the browser on to `/`, the first screen
/// that works: Today once the server fills it, Sources until then (issue 54).
fn screens_link(file: &server::ServerFile) {
    println!("Open the screens: {}?token={}", file.url, file.token);
}

enum Launch {
    Ready(String),
    /// Another process took the lock first.
    Held,
    Failed(String),
}

/// Start `rehearsal serve` in its own process group, and read the one line it prints.
fn launch(ctx: &Context) -> Launch {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return Launch::Failed(format!("cannot find this program's own file: {e}")),
    };
    let mut command = Process::new(exe);
    command
        .arg("--data")
        .arg(&ctx.data)
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Detached from the terminal's process group, so it outlives this command.
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return Launch::Failed(format!("the server could not be started: {e}")),
    };
    let stdout = child.stdout.take().expect("a piped stdout");
    let (said, heard) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = said.send(line);
    });
    let line = match heard.recv_timeout(READY_WAIT) {
        Ok(line) => line,
        Err(_) => {
            return Launch::Failed(format!(
                "the server did not say it was ready within {} s",
                READY_WAIT.as_secs()
            ));
        }
    };
    let line = line.trim_end();
    if let Some(url) = line.strip_prefix("ready ") {
        // Left running: it is the server now.
        return Launch::Ready(url.to_owned());
    }
    let _ = child.wait();
    match line.strip_prefix("error ") {
        _ if line == "held" => Launch::Held,
        Some(why) => Launch::Failed(why.to_owned()),
        None => Launch::Failed("the server stopped before it was ready".into()),
    }
}

/// `rehearsal serve`: the server. It prints one line, `ready <url>`, `held` or
/// `error <why>`, and then never writes to its output again.
fn serve(ctx: &Context, _args: &[String]) -> ExitCode {
    let say = |line: String| {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{}", line.replace('\n', " "));
        let _ = out.flush();
    };
    let options = Options::new(&ctx.data, ctx.version)
        .routes(modules::routes())
        .jobs(modules::jobs());
    let bound = match server::bind(options) {
        Ok(Bind::Bound(bound)) => bound,
        Ok(Bind::Held) => {
            say("held".into());
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            say(format!("error {e}"));
            return ExitCode::FAILURE;
        }
    };
    // Install bundled packs once, holding the folder lock, before serving.
    if let Err(e) = server::pack_routes::start(&ctx.data) {
        say(format!("error {e:#}"));
        return ExitCode::FAILURE;
    }
    match bound.publish() {
        Ok(running) => {
            say(format!("ready {}", running.info().url));
            running.wait();
            ExitCode::SUCCESS
        }
        Err(e) => {
            say(format!("error {e}"));
            ExitCode::FAILURE
        }
    }
}

/// `rehearsal down`.
fn down(ctx: &Context, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: rehearsal down");
        return ExitCode::from(2);
    }
    match server::down(&ctx.data) {
        Ok(Down::Stopped { url }) => println!("Stopped the server at {url}."),
        Ok(Down::Stale) => println!(
            "server.json was stale: no server held the lock on {}. Deleted it; nothing was \
             signalled.",
            ctx.data.display()
        ),
        Ok(Down::NotRunning) => println!("No server is running for {}.", ctx.data.display()),
        Err(e) => {
            eprintln!("rehearsal down: {e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// `rehearsal status`: from the running server if one answers, else from the folder.
fn show_status(ctx: &Context, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: rehearsal status");
        return ExitCode::from(2);
    }
    let found = match client::running_server(&ctx.data) {
        Some(file) => client::request(&file, "GET", "/status", Duration::from_secs(10))
            .map_err(|e| e.to_string())
            .and_then(|reply| {
                if reply.status != 200 {
                    return Err(format!(
                        "the server answered {}: {}",
                        reply.status, reply.body
                    ));
                }
                serde_json::from_str::<Status>(&reply.body).map_err(|e| e.to_string())
            }),
        None => status::offline(&ctx.data),
    };
    match found {
        Ok(status) => {
            print!("{}", status.render());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rehearsal status: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `rehearsal set <key> <value>`.
fn set(ctx: &Context, args: &[String]) -> ExitCode {
    let [key, value] = args else {
        eprintln!(
            "usage: rehearsal set <key> <value>\nThe settings are: {}.",
            settings::known_keys().join(", ")
        );
        return ExitCode::from(2);
    };
    match settings::set(&ctx.data, key, value) {
        Ok(()) => {
            println!(
                "Set {key} in {}.",
                ctx.data.join(folder::SETTINGS_FILE).display()
            );
            ExitCode::SUCCESS
        }
        Err(e @ (SetError::UnknownKey(_) | SetError::BadValue { .. })) => {
            eprintln!("rehearsal set: {e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("rehearsal set: {e}");
            ExitCode::FAILURE
        }
    }
}
