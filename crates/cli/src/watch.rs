//! An explicitly started foreground reader of one agent-published snapshot.
//! No connector credentials or offsets. The running server owns all writes.
use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};
use server::commands::{Command, CommandModule, Context};
use std::fs::{self, File, TryLockError};
use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const USAGE: &str = "watch <snapshot.json> --source <name> --account <id> [--every <seconds>] | watch status | watch stop";
const STATUS: &str = ".watch.json";
const STOP: &str = ".watch.stop";
const LIMIT: u64 = 64 * 1024 * 1024;

pub fn module() -> CommandModule {
    CommandModule {
        name: "watch",
        commands: vec![Command {
            name: "watch",
            about: USAGE,
            hidden: false,
            run: watch,
        }],
    }
}

fn watch(ctx: &Context, args: &[String]) -> ExitCode {
    match run(&ctx.data, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rehearsal watch: {e}");
            ExitCode::FAILURE
        }
    }
}

// The OS releases the lock even on Ctrl-C. A stale status never implies a live reader.
fn locked(file: &File) -> Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

fn run(root: &Path, args: &[String]) -> Result<()> {
    let lock = root.join(".watch.lock");
    if args == ["status"] || args == ["stop"] {
        if lock.try_exists()? {
            let file = File::options().read(true).write(true).open(lock)?;
            if locked(&file)? {
                if args == ["status"] {
                    let state = match fs::read_to_string(root.join(STATUS)) {
                        Ok(state) => state,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            json!({"state":"starting"}).to_string()
                        }
                        Err(e) => return Err(e.into()),
                    };
                    println!("{state}");
                    return Ok(());
                }
                if let Err(e) = File::create_new(root.join(STOP))
                    && e.kind() != std::io::ErrorKind::AlreadyExists
                {
                    return Err(e.into());
                }
                let start = Instant::now();
                while locked(&file)? {
                    ensure!(
                        start.elapsed() < Duration::from_secs(25),
                        "stop requested, still finishing the current page"
                    );
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
        println!("{}", json!({"state":"stopped"}));
        return Ok(());
    }
    let [path, s, source, a, account, flags @ ..] = args else {
        bail!(USAGE)
    };
    ensure!(
        s == "--source"
            && a == "--account"
            && !source.trim().is_empty()
            && !account.trim().is_empty(),
        USAGE
    );
    let every = match flags {
        [] => 10,
        [flag, n] if flag == "--every" => n.parse::<u64>().unwrap_or(0),
        _ => bail!(USAGE),
    };
    ensure!(
        (1..=3600).contains(&every),
        "--every must be 1 to 3600 seconds"
    );
    let server = server::client::running_server(root).context("run rehearsal up first")?;
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)?;
    ensure!(
        !locked(&file)?,
        "already watching in this folder. Use rehearsal watch status or watch stop"
    );
    let stop = root.join(STOP);
    if stop.try_exists()? {
        fs::remove_file(&stop)?;
    }
    let mut reader = Reader {
        server,
        source,
        account,
        path: Path::new(path),
        http: reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?,
        previous: None,
    };
    let mut status = json!({"state":"starting","snapshots":0});
    publish(root, &status)?;
    while !stop.try_exists()? {
        ensure!(
            server::folder::read_server_file(root)
                .is_some_and(|s| s.token == reader.server.token && s.port == reader.server.port),
            "server stopped or changed. Restart watch after rehearsal up"
        );
        let mut next = status.clone();
        next["reason"] = Value::Null;
        match reader.poll() {
            Ok(Some(counts)) => {
                next["state"] = "watching".into();
                next["snapshots"] = (status["snapshots"].as_u64().unwrap() + 1).into();
                next["counts"] = counts;
            }
            Ok(None) => next["state"] = "watching".into(),
            Err((state, reason)) => {
                next["state"] = state.into();
                next["reason"] = reason.into();
            }
        }
        if next != status {
            publish(root, &next)?;
            status = next;
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(every) && !stop.try_exists()? {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    fs::remove_file(stop)?;
    Ok(())
}

fn publish(root: &Path, value: &Value) -> Result<()> {
    let tmp = root.join(format!(".watch.{}.tmp", std::process::id()));
    File::create_new(&tmp)?.write_all(value.to_string().as_bytes())?;
    fs::rename(tmp, root.join(STATUS))?;
    println!("{value}");
    Ok(())
}

struct Reader<'a> {
    server: server::ServerFile,
    http: reqwest::blocking::Client,
    source: &'a str,
    account: &'a str,
    path: &'a Path,
    previous: Option<String>,
}

// Only fixed diagnostics and counts leave the reader. Server errors can contain source text.
type Problem = (&'static str, &'static str);
impl Reader<'_> {
    fn poll(&mut self) -> Result<Option<Value>, Problem> {
        let failed = (
            "error",
            "could not check local scope. Check rehearsal status",
        );
        let reply = server::client::request(&self.server, "GET", "/scope", Duration::from_secs(5))
            .map_err(|_| failed)?;
        if reply.status != 200 {
            return Err(failed);
        }
        let scopes: Value = serde_json::from_str(&reply.body).map_err(|_| failed)?;
        let scope = scopes["sources"]
            .as_array()
            .ok_or(failed)?
            .iter()
            .find(|s| s["source"] == self.source)
            .ok_or(("paused", "unknown source. Check rehearsal scope"))?;
        if scope["enabled"] != true
            || scope["marks"]["sensitive"] != false
            || scope["direct"] == true
            || scope["account_id"]
                .as_str()
                .is_some_and(|id| id != self.account)
            || !scope["allow"]
                .as_array()
                .is_some_and(|rules| !rules.is_empty())
        {
            return Err((
                "paused",
                "check source, account and approved handoff rules in rehearsal scope",
            ));
        }
        let unreadable = ("error", "expected a readable regular snapshot file");
        let meta = self.path.symlink_metadata().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ("waiting", "publish a snapshot at the selected path"),
            _ => unreadable,
        })?;
        if !meta.is_file() {
            return Err(unreadable);
        }
        let mut bytes = Vec::new();
        File::open(self.path)
            .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|_| unreadable)?;
        if bytes.len() as u64 > LIMIT {
            return Err(("error", "snapshot exceeds 64 MiB"));
        }
        let page: ingest::handoff::Page = serde_json::from_slice(&bytes)
            .map_err(|_| ("error", "publish one complete JSON handoff page"))?;
        if page.source != self.source || page.account_id != self.account {
            return Err(("error", "snapshot source or account does not match"));
        }
        if page.cursor.is_some() {
            return Err(("error", "publish a full snapshot without a cursor"));
        }
        let key = kernel::ledger::digest(&(&page, &scope["allow"], &scope["block"]));
        if self.previous.as_ref() == Some(&key) {
            return Ok(None);
        }
        let refused = (
            "error",
            "ingest failed. Check the page and rehearsal scope. Retrying",
        );
        let response = self
            .http
            .post(format!("http://127.0.0.1:{}/ingest", self.server.port))
            .bearer_auth(&self.server.token)
            .header("Content-Type", "application/json")
            .body(bytes)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.bytes())
            .map_err(|_| refused)?;
        let mut result: Value = serde_json::from_slice(&response).map_err(|_| refused)?;
        if !result["counts"].is_object() {
            return Err(refused);
        }
        self.previous = Some(key);
        Ok(Some(result["counts"].take()))
    }
}
