//! Offline, user-initiated repair for historical file imports. No HTTP or
//! agent tool can authorize erasure.

use std::io::{self, Write};
use std::process::ExitCode;

use ingest::retention::Inventory;
use server::commands::{Command, CommandModule, Context};
use server::folder::FolderLock;
use server::screens::{importer_for, kept_name};

pub fn module() -> CommandModule {
    CommandModule {
        name: "retention",
        commands: vec![Command {
            name: "retention",
            about: "Review restricted originals offline (--dry-run), or confirm cleanup (--apply)",
            hidden: false,
            run,
        }],
    }
}

fn is_drop(name: &str) -> bool {
    kept_name(name).as_deref() == Some(name) && importer_for(name).is_some()
}

fn run(cx: &Context, args: &[String]) -> ExitCode {
    let apply = match args {
        [] => false,
        [flag] if flag == "--dry-run" => false,
        [flag] if flag == "--apply" => true,
        _ => {
            eprintln!("usage: rehearsal retention [--dry-run | --apply]");
            return ExitCode::from(2);
        }
    };
    match review(cx, apply) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("retention: {e}");
            ExitCode::FAILURE
        }
    }
}

fn review(cx: &Context, apply: bool) -> Result<(), Box<dyn std::error::Error>> {
    let root = &cx.data;
    let _lock = if apply {
        Some(
            FolderLock::try_take(root)?
                .ok_or("stop the server with rehearsal down before cleanup")?,
        )
    } else {
        None
    };
    let plan = Inventory::inspect(root, is_drop)?;
    print!("{}", plan.report());
    if plan.is_empty() {
        return Ok(());
    }
    println!(
        "Cleanup removes the listed archives and identical inbox exports, replaces allowed citations with individual records, and erases rejected records and dependent memory from the store and snapshots. It clears the response cache in affected databases and marks affected runs as unavailable for replay."
    );
    if !apply {
        println!("Dry run only. Use rehearsal retention --apply to review and confirm.");
        return Ok(());
    }
    print!("Type erase to confirm permanent cleanup: ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if answer.trim() != "erase" {
        return Err("cancelled".into());
    }
    plan.apply(root, is_drop)?;
    if !Inventory::inspect(root, is_drop)?.is_empty() {
        return Err("cleanup incomplete, review the inventory again".into());
    }
    println!("Cleanup verified.");
    Ok(())
}
