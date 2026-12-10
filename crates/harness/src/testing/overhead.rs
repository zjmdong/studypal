//! Measuring the harness's own overhead (harness.md §12): the time from receiving the
//! student's input to calling `Provider::chat()`. H-14 uses it for the CI gate of at most
//! 20 ms, with a [`FakeProvider`](super::FakeProvider) so no network time is counted.

use super::fake::FakeProvider;
use std::future::Future;
use std::time::{Duration, Instant};

/// The CI gate H-14 applies to the median overhead.
pub const OVERHEAD_LIMIT: Duration = Duration::from_millis(20);

/// Started when the input arrives; read when the provider was called.
#[derive(Clone, Copy, Debug)]
pub struct Probe {
    input_at: Instant,
}

impl Probe {
    /// The student's input arrived now.
    pub fn start() -> Probe {
        Probe {
            input_at: Instant::now(),
        }
    }

    pub fn input_at(&self) -> Instant {
        self.input_at
    }

    /// Time from the input to the fake's first `chat()` call after it, if there was one.
    pub fn until_first_call(&self, fake: &FakeProvider) -> Option<Duration> {
        fake.received()
            .iter()
            .map(|r| r.at)
            .filter(|at| *at >= self.input_at)
            .min()
            .map(|at| at - self.input_at)
    }
}

/// Overhead over several runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overhead {
    pub runs: usize,
    pub median: Duration,
    pub p95: Duration,
    pub max: Duration,
}

impl Overhead {
    /// Summarises samples. `None` for none.
    pub fn of(samples: &[Duration]) -> Option<Overhead> {
        if samples.is_empty() {
            return None;
        }
        let mut sorted = samples.to_vec();
        sorted.sort();
        let at = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
        Some(Overhead {
            runs: sorted.len(),
            median: at(0.5),
            p95: at(0.95),
            max: sorted[sorted.len() - 1],
        })
    }

    /// Whether the median stays within `limit`.
    pub fn within(&self, limit: Duration) -> bool {
        self.median <= limit
    }
}

/// Runs `turn` `runs` times, each with a fresh fake from `fake` and a [`Probe`] started
/// just before, and measures input → first `chat()` call. A run whose turn never calls the
/// provider is an error: the overhead would be meaningless.
pub async fn measure<F, Fut>(
    runs: usize,
    mut fake: impl FnMut() -> FakeProvider,
    mut turn: F,
) -> Result<Overhead, String>
where
    F: FnMut(FakeProvider, Probe) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut samples = Vec::with_capacity(runs);
    for run in 0..runs {
        let provider = fake();
        let probe = Probe::start();
        turn(provider.clone(), probe).await;
        let elapsed = probe
            .until_first_call(&provider)
            .ok_or_else(|| format!("run {run}: the provider was never called"))?;
        samples.push(elapsed);
    }
    Overhead::of(&samples).ok_or_else(|| "no runs".to_owned())
}
