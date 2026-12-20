//! Prometheus 0.0.4 exposition of the existing fixed-cardinality atomics.
//! No second recorder or dynamic label registry is needed on instrumentation paths.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use std::fmt::Write;

use super::*;

fn counter(out: &mut String, name: &str, value: u64) {
    let _ = writeln!(out, "# TYPE rsctf_{name} counter\nrsctf_{name} {value}");
}

fn histogram(out: &mut String, name: &str, value: HistogramSnapshot) {
    let _ = writeln!(out, "# TYPE rsctf_{name}_seconds histogram");
    let mut cumulative = 0;
    for (bound, count) in value.upper_bounds_micros.iter().zip(value.counts) {
        cumulative += count;
        let bound = if *bound == u64::MAX {
            "+Inf".into()
        } else {
            (*bound as f64 / 1_000_000.0).to_string()
        };
        let _ = writeln!(
            out,
            "rsctf_{name}_seconds_bucket{{le=\"{bound}\"}} {cumulative}"
        );
    }
    let _ = writeln!(
        out,
        "rsctf_{name}_seconds_sum {}\nrsctf_{name}_seconds_count {}",
        value.total_micros as f64 / 1_000_000.0,
        cumulative
    );
}

pub(crate) fn render(pool_size: u32, pool_idle: usize) -> String {
    let mut out = String::with_capacity(16 * 1024);
    counter(
        &mut out,
        "telemetry_dropped_total",
        crate::services::error_inbox::DROPPED.load(Relaxed),
    );
    counter(
        &mut out,
        "telemetry_captured_total",
        crate::services::error_inbox::CAPTURED.load(Relaxed),
    );
    counter(
        &mut out,
        "http_client_errors_total",
        crate::services::error_inbox::CLIENT_ERRORS.load(Relaxed),
    );
    for (name, value) in [
        ("cache_l1_hits_total", &CACHE_L1_HITS),
        ("cache_l1_misses_total", &CACHE_L1_MISSES),
        ("cache_l2_hits_total", &CACHE_L2_HITS),
        ("cache_l2_misses_total", &CACHE_L2_MISSES),
        ("asset_gate_hits_total", &ASSET_GATE_HITS),
        ("asset_gate_queries_total", &ASSET_GATE_QUERIES),
        ("asset_gate_unavailable_total", &ASSET_GATE_UNAVAILABLE),
        ("asset_storage_reads_total", &ASSET_STORAGE_READS),
        ("checker_started_total", &CHECKER_STARTED),
        ("checker_completed_total", &CHECKER_COMPLETED),
        ("checker_timed_out_total", &CHECKER_TIMED_OUT),
        ("checker_no_runway_total", &CHECKER_NO_RUNWAY),
        ("control_job_started_total", &CONTROL_JOB_STARTED),
        ("control_job_failed_total", &CONTROL_JOB_FAILED),
        ("control_job_succeeded_total", &CONTROL_JOB_SUCCEEDED),
        ("network_acknowledged_total", &NETWORK_ACKNOWLEDGED),
        ("network_notify_errors_total", &NETWORK_NOTIFY_ERRORS),
        ("network_listener_errors_total", &NETWORK_LISTENER_ERRORS),
        ("network_reconnects_total", &NETWORK_RECONNECTS),
        ("network_recovered_total", &NETWORK_RECOVERED),
        ("network_reconcile_errors_total", &NETWORK_RECONCILE_ERRORS),
        ("network_wait_timeouts_total", &NETWORK_WAIT_TIMEOUTS),
    ] {
        counter(&mut out, name, value.load(Relaxed));
    }
    for (name, value) in [
        ("cache_read", &CACHE_READ),
        ("cache_l2_read", &CACHE_L2_READ),
        ("checker_scheduling_delay", &CHECKER_SCHEDULING_DELAY),
        ("checker_execution", &CHECKER_EXECUTION),
        ("scoreboard_rebuild", &SCOREBOARD_REBUILD),
        ("transaction_acquire", &TRANSACTION_ACQUIRE),
        ("control_job_queue_delay", &CONTROL_JOB_QUEUE_DELAY),
        ("control_job_execution", &CONTROL_JOB_EXECUTION),
        ("network_apply_wait", &NETWORK_APPLY_WAIT),
    ] {
        histogram(&mut out, name, value.snapshot());
    }
    let _ = writeln!(
        out,
        "# TYPE rsctf_database_pool_connections gauge\nrsctf_database_pool_connections {pool_size}"
    );
    let _ = writeln!(
        out,
        "# TYPE rsctf_database_pool_idle gauge\nrsctf_database_pool_idle {pool_idle}"
    );
    use crate::services::observability_state as durable;
    for (name, metric_type, values) in [
        (
            "control_job_reclaimed_total",
            "counter",
            &durable::RECLAIMED,
        ),
        (
            "control_job_retry_succeeded_total",
            "counter",
            &durable::RETRY_SUCCEEDED,
        ),
        (
            "control_job_retry_failed_total",
            "counter",
            &durable::RETRY_FAILED,
        ),
        ("control_jobs_queued", "gauge", &durable::QUEUED),
        ("control_jobs_running", "gauge", &durable::RUNNING),
        ("control_jobs_expired_leases", "gauge", &durable::EXPIRED),
        (
            "control_jobs_oldest_queued_seconds",
            "gauge",
            &durable::OLDEST,
        ),
    ] {
        let _ = writeln!(out, "# TYPE rsctf_{name} {metric_type}");
        for (kind, value) in durable::JOB_KINDS.iter().zip(values) {
            let _ = writeln!(
                out,
                "rsctf_{name}{{kind=\"{kind}\"}} {}",
                value.load(Relaxed)
            );
        }
    }
    for (name, value) in [
        ("network_pending_generations", &durable::NETWORK_PENDING),
        (
            "network_latest_pending_age_seconds",
            &durable::NETWORK_PENDING_AGE,
        ),
        ("worker_certificates_expired", &durable::WORKER_CERT_EXPIRED),
        (
            "worker_certificates_expiring_7_days",
            &durable::WORKER_CERT_7_DAYS,
        ),
        (
            "worker_certificates_expiring_30_days",
            &durable::WORKER_CERT_30_DAYS,
        ),
        (
            "durable_metrics_sample_timestamp_seconds",
            &durable::SAMPLED_AT,
        ),
    ] {
        let _ = writeln!(
            out,
            "# TYPE rsctf_{name} gauge\nrsctf_{name} {}",
            value.load(Relaxed)
        );
    }
    counter(
        &mut out,
        "durable_metrics_sample_errors_total",
        durable::SAMPLE_ERRORS.load(Relaxed),
    );
    for (name, value) in crate::services::ad_vpn::lease_metrics() {
        let _ = writeln!(out, "# TYPE rsctf_{name} gauge\nrsctf_{name} {value}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histogram_uses_cumulative_buckets_seconds_and_matching_infinity_count() {
        let value = Histogram::new();
        for micros in [5, 50, 500, 50_000_000] {
            value.observe(Duration::from_micros(micros));
        }
        let mut out = String::new();
        histogram(&mut out, "test", value.snapshot());
        assert!(out.contains("rsctf_test_seconds_bucket{le=\"0.00001\"} 1\n"));
        assert!(out.contains("rsctf_test_seconds_bucket{le=\"0.0001\"} 2\n"));
        assert!(out.contains("rsctf_test_seconds_bucket{le=\"+Inf\"} 4\n"));
        assert!(out.contains("rsctf_test_seconds_count 4\n"));
        assert!(out.contains("rsctf_test_seconds_sum 50.000555\n"));
    }

    #[test]
    fn exporter_has_a_fixed_small_series_budget() {
        let out = render(50, 12);
        assert!(out.len() < 20_000);
        let samples = out.lines().filter(|line| !line.starts_with('#'));
        assert_eq!(samples.clone().count(), 260);
        let mut assets = samples
            .clone()
            .filter(|line| line.starts_with("rsctf_asset_"));
        assert_eq!(assets.clone().count(), 4);
        assert!(assets.all(|line| !line.contains('{')));
        for kind in crate::services::observability_state::JOB_KINDS {
            let label = format!("{{kind=\"{kind}\"}}");
            assert_eq!(
                samples.clone().filter(|line| line.contains(&label)).count(),
                7
            );
        }
        assert!(out.contains("rsctf_network_apply_wait_seconds_bucket{le=\"+Inf\"} "));
        assert!(out.contains("rsctf_network_pending_generations "));
        assert!(out.contains("rsctf_database_pool_connections 50\n"));
    }
}
