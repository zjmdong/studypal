//! Test tools for the harness and the app (harness.md §12), behind the `testing`
//! feature: a scripted model source and a way to measure the harness's own overhead.
//! Other crates' tests enable it with `studypal-harness = { features = ["testing"] }`.

mod fake;
mod overhead;

pub use fake::{FakeProvider, Received, Script, Step};
pub use overhead::{measure, Overhead, Probe, OVERHEAD_LIMIT};
