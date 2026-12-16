//! Convert one-shot Docker counters into admin inventory samples.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use bollard::container::Stats;
use bollard::models::ContainerInspectResponse;
use moka::future::Cache;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

fn sum_interfaces(mut counters: impl Iterator<Item = (u64, u64)>) -> Option<(u64, u64)> {
    let first = counters.next()?;
    counters.try_fold(first, |(rx, tx), (read, sent)| {
        Some((rx.checked_add(read)?, tx.checked_add(sent)?))
    })
}

pub(crate) fn network_bytes(stats: &Stats) -> Option<(u64, u64)> {
    let interfaces = stats.networks.iter().flat_map(|networks| networks.values());
    sum_interfaces(interfaces.map(|nic| (nic.rx_bytes, nic.tx_bytes))).or_else(|| {
        stats
            .network
            .as_ref()
            .map(|nic| (nic.rx_bytes, nic.tx_bytes))
    })
}

// Docker's one-shot response can omit the previous CPU counters. Keep only
// two numbers per recent runtime so refreshing a page needs no second request.
static CPU_BASELINES: LazyLock<Cache<String, (Instant, u64)>> = LazyLock::new(|| {
    Cache::builder()
        .max_capacity(2048)
        .time_to_live(Duration::from_secs(90))
        .build()
});

fn cpu_fraction(current: u64, previous: u64, elapsed: Duration) -> Option<f64> {
    if elapsed.is_zero() {
        return None;
    }
    Some(current.checked_sub(previous)? as f64 / elapsed.as_nanos() as f64)
}

pub(crate) async fn cpu_usage(
    id: &str,
    stats: &Stats,
    info: &ContainerInspectResponse,
) -> Option<f64> {
    let total = stats.cpu_stats.cpu_usage.total_usage;
    let now = Instant::now();
    let previous = CPU_BASELINES.get(id).await;
    CPU_BASELINES.insert(id.to_owned(), (now, total)).await;
    if let Some((at, counter)) = previous {
        if let Some(usage) = cpu_fraction(total, counter, now.saturating_duration_since(at)) {
            return Some(usage);
        }
    }
    // First sample or a reset counter. Average over this container's uptime.
    let start = info.state.as_ref()?.started_at.as_deref()?;
    let started = chrono::DateTime::parse_from_rfc3339(start).ok()?;
    let uptime = chrono::Utc::now()
        .signed_duration_since(started)
        .to_std()
        .ok()?;
    cpu_fraction(total, 0, uptime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_distinguishes_missing_from_idle_and_sums_interfaces() {
        assert_eq!(sum_interfaces(std::iter::empty()), None);
        assert_eq!(sum_interfaces([(0, 0)].into_iter()), Some((0, 0)));
        assert_eq!(sum_interfaces([(2, 3), (5, 9)].into_iter()), Some((7, 12)));
        assert_eq!(sum_interfaces([(u64::MAX, 0), (1, 1)].into_iter()), None);
    }

    #[test]
    fn cpu_tracks_elapsed_core_time_and_rejects_counter_resets() {
        let interval = Duration::from_secs(2);
        assert_eq!(cpu_fraction(1_000_000_100, 100, interval), Some(0.5));
        assert_eq!(cpu_fraction(200, 200, interval), Some(0.0));
        assert_eq!(cpu_fraction(1, 200, interval), None);
        assert_eq!(cpu_fraction(3, 2, Duration::ZERO), None);
    }
}
