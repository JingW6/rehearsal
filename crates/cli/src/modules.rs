//! The three registries (design §15): HTTP routes, CLI commands and scheduled jobs. Each
//! is a list a package adds one module to. A package adds its own line here and edits no
//! one else's module. A name registered twice fails at start, and the message names both
//! modules.

use schedule::JobModule;
use server::RouteModule;
use server::commands::CommandModule;

/// Every HTTP route module.
pub fn routes() -> Vec<RouteModule> {
    vec![
        // 1.4 · server shell: /health, /status, /shutdown, /events.
        server::core_routes(),
    ]
}

/// Every CLI command module.
pub fn commands() -> Vec<CommandModule> {
    vec![
        // 1.4 · server shell: up, down, status, set.
        crate::shell::module(),
    ]
}

/// Every scheduled job module.
pub fn jobs() -> Vec<JobModule> {
    vec![
        // 1.4 · server shell: the daily snapshot.
        schedule::snapshot::module(),
    ]
}
