//! The agent transport has no listening port and writes only JSON-RPC on stdout.
use server::{
    client,
    commands::{Command, CommandModule, Context},
};
use std::{
    io::{self, BufRead, Write},
    process::{ExitCode, Stdio},
};

pub fn module() -> CommandModule {
    CommandModule {
        name: "mcp",
        commands: vec![Command {
            name: "mcp",
            about: "Serve Rehearsal tools over stdio",
            hidden: false,
            run,
        }],
    }
}
fn run(ctx: &Context, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: rehearsal mcp");
        return ExitCode::from(2);
    }
    if let Err(e) = serve(ctx) {
        eprintln!("rehearsal mcp: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
fn serve(ctx: &Context) -> io::Result<()> {
    if client::running_server(&ctx.data).is_none() {
        let status = std::process::Command::new(std::env::current_exe()?)
            .arg("--data")
            .arg(&ctx.data)
            .arg("up")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(io::Error::other("server could not start"));
        }
    }
    let door = server::mcp::Door::new(&ctx.data, std::env::var("REHEARSAL_HANDOFF_SOURCE").ok())?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        const LIMIT: u64 = 64 << 20;
        if std::io::Read::take(&mut input, LIMIT).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if line.len() as u64 >= LIMIT {
            return Err(io::Error::other("request exceeds 64 MiB"));
        }
        if let Some(reply) = door.request(&line) {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}
