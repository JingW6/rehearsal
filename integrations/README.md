# integrations

The Claude Code plugin and the Codex skills, thin launchers for the local server (design §06, §11).

Seven commands, one per job: recommend, simulate, rehearse, context, sync, add and ledger. Each runs only when you type it: every skill sets `disable-model-invocation: true`, and each Codex skill sets `allow_implicit_invocation: false` in `agents/openai.yaml`. No skill can erase, install a pack, allow code or change a setting; those are commands you type in a terminal.

## Claude Code

`claude/` is the plugin. `bin/rehearsal` fetches the release archive for this machine on first use, checks it against the hash pinned in `release.pins`, and runs it; `.mcp.json` starts `rehearsal mcp` through it. Commands: `/recommend`, `/simulate`, `/rehearse`, `/rehearsal:context`, `/sync`, `/add`, `/ledger`.

```bash
claude --plugin-dir integrations/claude
```

## Codex

Put the `rehearsal` binary on your PATH, copy or link the seven folders in `codex/skills/` into `~/.agents/skills/`, and add the server to `~/.codex/config.toml`:

```toml
[mcp_servers.rehearsal]
command = "rehearsal"
args = ["mcp"]
```

Mention a skill to run it: `$rehearsal-sync`.

## Release

`release/build` makes one signed archive for this machine, notarized on macOS, adds it to `SHA256SUMS`, and pins its hash in `claude/release.pins`. Run it once on each platform at release.
