//! `rehearsal pack allow <pack>` (package 6.2, sentence 13): allow the code of one
//! content hash. It prints the components first and asks; only a yes sends the hash it
//! showed you.

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};
use server::commands::Context;
use std::io::{self, BufRead, Write};
use std::process::ExitCode;

pub fn run(ctx: &Context, pack: &str) -> ExitCode {
    let stdin = io::stdin();
    match allow(ctx, pack, &mut stdin.lock(), &mut io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rehearsal pack allow: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn allow(ctx: &Context, pack: &str, input: &mut impl BufRead, out: &mut impl Write) -> Result<()> {
    let review = crate::intake::post(ctx, "/pack/review", json!({ "pack": pack }))?;
    let hash = review["hash"]
        .as_str()
        .context("The review names no hash")?;
    writeln!(out, "{pack} · {hash}")?;
    writeln!(
        out,
        "Code runs with no files, no network and no clock except what the kernel hands it."
    )?;
    let components = review["components"]
        .as_array()
        .context("The review lists no components")?;
    let mut refused = false;
    for c in components {
        let name = c["component"]["component"].as_str().unwrap_or_default();
        let file = c["file"].as_str().unwrap_or_default();
        if let Some(i) = c["check"].get("Ok") {
            let imports: Vec<&str> = i["imports"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let imports = if imports.is_empty() {
                "imports nothing".to_owned()
            } else {
                format!("imports {}", imports.join(", "))
            };
            writeln!(
                out,
                "  {name}  {}  {file}  {} bytes  sha256:{}  {imports}",
                i["kind"].as_str().unwrap_or_default(),
                i["bytes"],
                i["hash"].as_str().unwrap_or_default(),
            )?;
        } else {
            refused = true;
            let why = c["check"]["Err"].as_str().unwrap_or("it cannot be read");
            writeln!(out, "  {name}  {file}  refused: {why}")?;
        }
    }
    if refused {
        bail!("the code of {pack} cannot be allowed");
    }
    if review["allowed"].as_bool() == Some(true) {
        writeln!(out, "Already allowed at this hash.")?;
        return Ok(());
    }
    write!(out, "Allow this code, at this hash only? [y/N] ")?;
    out.flush()?;
    let mut line = String::new();
    ensure!(
        input.read_line(&mut line)? > 0,
        "Input ended before confirmation"
    );
    if !matches!(line.trim().to_lowercase().as_str(), "y" | "yes") {
        writeln!(out, "Not allowed. The code of {pack} stays off.")?;
        return Ok(());
    }
    crate::intake::post(ctx, "/pack/allow", json!({ "pack": pack, "hash": hash }))?;
    writeln!(
        out,
        "Allowed {pack} · {hash}. An update turns it off until you allow it again."
    )?;
    Ok(())
}
