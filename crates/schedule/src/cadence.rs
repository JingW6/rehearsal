//! The cadences of section 08, "Running the app": sync every 30 minutes while the server
//! runs, consolidate nightly, refit, calibrate and review weekly, rebuild cards monthly,
//! and a snapshot daily. Each job is registered by the package that owns the work, with
//! one of these as its period.

use kernel::nouns::Span;

/// Sync, while the server runs.
pub const EVERY_30_MINUTES: Span = Span(30 * 60);
/// Consolidation.
pub const NIGHTLY: Span = Span(86_400);
/// The snapshot.
pub const DAILY: Span = Span(86_400);
/// Refit, calibrate and review.
pub const WEEKLY: Span = Span(7 * 86_400);
/// Rebuilding cards: every thirty days.
pub const MONTHLY: Span = Span(30 * 86_400);
