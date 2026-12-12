//! What the app advises from runs (design §05 "How the engine plays one run", §08
//! "Simulation job" and the "Runs and recommendations" defaults).
//!
//! - [`runs`]: run sets (package 4.1). A choice played forward 40 times, more until the
//!   leading share is known to within 5 points, never more than 200; an 80% interval;
//!   every choice shrunk toward one anchor by the same weight; paths clustered after the
//!   fact; sensitivity runs; a failed run retried once on its seed and then shown in a
//!   "failed" share; a job out of budget paused as "needs budget".
//!
//! Results are worded as shares of runs, never as chances. Nothing here sends anything:
//! a voice reply is text in a run, and a run is never a message.

#![forbid(unsafe_code)]

pub mod runs;
