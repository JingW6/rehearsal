//! `rehearsal service install` (design §11, "service install": start at login; package
//! 6.3, build 7). The server for this data folder starts when you log in: a launch agent
//! on macOS, a systemd user unit on Linux, a scheduled task on Windows. Each runs
//! `rehearsal --data <folder> serve`, the same server `up` starts. Installing again
//! replaces the entry; the command prints how to take it away.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};

use server::commands::{Command, CommandModule, Context};

pub fn module() -> CommandModule {
    CommandModule {
        name: "service",
        commands: vec![Command {
            name: "service",
            about: "service install   Start the server for this data folder when you log in",
            hidden: false,
            run,
        }],
    }
}

/// The launch agent's label and the unit's name.
pub const LABEL: &str = "local.rehearsal.serve";

fn run(ctx: &Context, args: &[String]) -> ExitCode {
    if args != ["install"] {
        eprintln!("usage: rehearsal service install");
        return ExitCode::from(2);
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            eprintln!("rehearsal service: cannot find this program's own file: {e}");
            return ExitCode::FAILURE;
        }
    };
    let made = if cfg!(target_os = "macos") {
        launch_agent(&exe, &ctx.data)
    } else if cfg!(windows) {
        scheduled_task(&exe, &ctx.data)
    } else {
        user_unit(&exe, &ctx.data)
    };
    match made {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rehearsal service: {e}");
            ExitCode::FAILURE
        }
    }
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| "neither HOME nor USERPROFILE is set".into())
}

fn text(p: &Path) -> Result<String, String> {
    p.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{} is not UTF-8", p.display()))
}

/// The environment the server needs that a login session does not give it: where keys
/// are kept, when that is not the system keychain.
fn environment() -> Vec<(String, String)> {
    std::env::var(store::key::KEYCHAIN_ENV)
        .ok()
        .filter(|v| !v.is_empty())
        .map(|v| vec![(store::key::KEYCHAIN_ENV.to_owned(), v)])
        .unwrap_or_default()
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn run_tool(program: &str, args: &[&str]) -> Result<(), String> {
    let out = Process::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program} could not be run: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// The launch agent's file, for this program and folder.
pub fn plist(exe: &Path, data: &Path, env: &[(String, String)]) -> Result<String, String> {
    let args = [text(exe)?, "--data".into(), text(data)?, "serve".into()];
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n",
    );
    out.push_str(&format!("  <key>Label</key>\n  <string>{LABEL}</string>\n"));
    out.push_str("  <key>ProgramArguments</key>\n  <array>\n");
    for a in &args {
        out.push_str(&format!("    <string>{}</string>\n", xml(a)));
    }
    out.push_str("  </array>\n");
    if !env.is_empty() {
        out.push_str("  <key>EnvironmentVariables</key>\n  <dict>\n");
        for (k, v) in env {
            out.push_str(&format!(
                "    <key>{}</key>\n    <string>{}</string>\n",
                xml(k),
                xml(v)
            ));
        }
        out.push_str("  </dict>\n");
    }
    out.push_str(
        "  <key>RunAtLoad</key>\n  <true/>\n  <key>KeepAlive</key>\n  <false/>\n\
         <key>ProcessType</key>\n  <string>Background</string>\n</dict>\n</plist>\n",
    );
    Ok(out)
}

fn launch_agent(exe: &Path, data: &Path) -> Result<Vec<String>, String> {
    let dir = home()?.join("Library/LaunchAgents");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join(format!("{LABEL}.plist"));
    fs::write(&file, plist(exe, data, &environment())?)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let uid = Process::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or("the user id could not be read")?;
    let domain = format!("gui/{uid}");
    let path = text(&file)?;
    // A launch agent loaded before is replaced; one that was not is no error.
    let _ = run_tool("launchctl", &["bootout", &format!("{domain}/{LABEL}")]);
    run_tool("launchctl", &["bootstrap", &domain, &path])?;
    Ok(vec![
        format!("Installed {path}."),
        format!("The server for {} starts when you log in.", data.display()),
        format!("To stop that: launchctl bootout {domain}/{LABEL}, then delete the file."),
    ])
}

/// The systemd user unit, for this program and folder.
pub fn unit(exe: &Path, data: &Path, env: &[(String, String)]) -> Result<String, String> {
    let quote = |s: String| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let mut out = format!(
        "[Unit]\nDescription=Rehearsal server for {}\n\n[Service]\nType=simple\n\
         ExecStart={} --data {} serve\n",
        data.display(),
        quote(text(exe)?),
        quote(text(data)?)
    );
    for (k, v) in env {
        out.push_str(&format!("Environment={}\n", quote(format!("{k}={v}"))));
    }
    out.push_str("\n[Install]\nWantedBy=default.target\n");
    Ok(out)
}

fn user_unit(exe: &Path, data: &Path) -> Result<Vec<String>, String> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .map_or_else(|| home().map(|h| h.join(".config")), Ok)?;
    let dir = config.join("systemd/user");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join("rehearsal.service");
    fs::write(&file, unit(exe, data, &environment())?)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    run_tool("systemctl", &["--user", "daemon-reload"])?;
    run_tool("systemctl", &["--user", "enable", "rehearsal.service"])?;
    Ok(vec![
        format!("Installed {}.", file.display()),
        format!("The server for {} starts when you log in.", data.display()),
        "To stop that: systemctl --user disable rehearsal.service, then delete the file.".into(),
    ])
}

fn scheduled_task(exe: &Path, data: &Path) -> Result<Vec<String>, String> {
    let command = format!("\"{}\" --data \"{}\" serve", text(exe)?, text(data)?);
    run_tool(
        "schtasks",
        &[
            "/Create",
            "/F",
            "/SC",
            "ONLOGON",
            "/TN",
            "Rehearsal",
            "/TR",
            &command,
        ],
    )?;
    Ok(vec![
        "Installed the scheduled task Rehearsal.".into(),
        format!("The server for {} starts when you log in.", data.display()),
        "To stop that: schtasks /Delete /TN Rehearsal.".into(),
    ])
}
