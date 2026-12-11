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
        // 2.1 · records in: /sync, /ingest, /add, /scope.
        server::ingest_routes::routes::<ingest::Unwired>(),
    ]
}

/// Every CLI command module.
pub fn commands() -> Vec<CommandModule> {
    vec![
        // 1.4 · server shell: up, down, status, set.
        crate::shell::module(),
        // 2.1 · records in: sync, add, ingest --stdin, scope.
        crate::records::module(),
    ]
}

/// Every scheduled job module.
pub fn jobs() -> Vec<JobModule> {
    vec![
        // 1.4 · server shell: the daily snapshot.
        schedule::snapshot::module(),
        // 2.1 · records in: sync every 30 minutes.
        ingest::job::module::<ingest::Unwired>(),
        // 3.1 · memory: consolidate when due, rebuild and compare cards monthly.
        memory::job::module(),
    ]
}
