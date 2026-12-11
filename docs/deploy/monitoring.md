# Runtime monitoring

Use the [error inbox](error-inbox.md) for individual application failures and
participant feedback. Metrics remain aggregate operational counters.

The admin dashboard displays a container bridge warning after a managed launch
reports a network attachment failure. `/api/admin/runtime/docker-bridge` requires
an administrator session and reads the shared last observed outcome. This is
lifecycle evidence, not a probe of the host kernel: valid Docker network metadata
does not prove the bridge interface exists. A successful container request clears
the warning; an idle runtime does not establish recovery. RSCTF does not repair
host interfaces. Administrators should check the configured bridge and Docker
daemon on the affected host.

Create/start infrastructure outages return HTTP 503 with `Retry-After: 5` and
classification `ContainerRuntimeUnavailable`. The error inbox records typed game,
challenge and operation IDs and phase `Create`, `Start`, or `NetworkAttach` without
daemon error text. Participants can retry their existing operation after recovery;
a retained CREATED container is adopted instead of creating a second workload.

Every serving role exposes `GET /metrics` in Prometheus text format alongside
its health endpoints. Set `RSCTF_METRICS_TOKEN` to a randomly generated token of
at least 32 characters and configure the scraper's Bearer authorization header.
Missing, short, or incorrect tokens receive HTTP 401. Keep this route restricted
to the monitoring network at ingress; health probes remain independent.
The token is captured when the HTTP router starts; restart the replica when
rotating it. Scrapes do not reread process environment or acquire database connections.

Scrape each replica directly. Set bounded target labels such as `role`, `instance`,
and `installation` in Prometheus service discovery. Scraping a load balancer hides
individual replicas and makes process counters appear to reset between requests.

The existing `/api/admin/realtime/metrics` JSON contract is preserved. Both
representations use the same fixed-cardinality atomics. Each replica exports
204 series, including five per control-job kind. This count stays fixed as the
number of teams, services, and patch revisions grows.
The exporter omits user IDs, flags, paths, credentials, and cache keys.
The exporter does not query PostgreSQL or allocate a second metrics registry.

- Cache L1/L2 hits and misses are cumulative counters; use `rate()` when combining
  replicas. `cache_read_seconds` and `cache_l2_read_seconds` include misses.
- Checker scheduling delay, execution, and scoreboard rebuild timings are
  cumulative histograms with seconds as their unit. Histogram buckets include
  `+Inf`; `_count` equals that bucket. Use `histogram_quantile()` over the sum of
  bucket rates, grouped by `le` and role, rather than averaging replica quantiles.
- Control-job start, success, and failure counters describe executor attempts.
  Queue delay measures time from durable creation to execution, including prior
  attempts; execution timing includes failed and cancelled futures. A restart
  resets process counters but does not erase durable job history.
- `control_job_reclaimed_total{kind}` counts committed claims of expired running
  leases, using the same eight fixed job kinds. It excludes first claims, busy
  polls, and work returned to the queue before execution during graceful drain.
  Sum its `rate()` across replicas; unlike durable backlog gauges, it is a process
  counter. A rising rate indicates recovery attempts, not successful completion.
- `transaction_acquire_seconds` includes pool waiting and the `BEGIN` handshake
  for the shared cancellation-safe transaction helpers. It does not represent
  every standalone query's checkout time. Pool size and idle connections are
  gauges; compare them per replica with its configured pool budget.
- Durable queued/running/expired-lease counts and oldest queued age are sampled
  every 30 seconds, with a three-second query budget. The eight job-kind labels
  come from a fixed allowlist. These are installation-wide snapshots: aggregate
  with `max`, not `sum`, across replicas. Expired leases are recoverable attempts,
  not proof that a retry succeeded. Alert on queued age above the gameplay budget
  or expired leases that remain across successive samples.
- Active worker certificate gauges count expired certificates and certificates
  expiring within seven/thirty days. The windows overlap. Disabled workers are
  excluded. Alert at thirty days, escalate at seven, and use the authenticated
  worker administration view to identify the affected worker; identities are
  deliberately excluded from metric labels.
- Alert if `time() - rsctf_durable_metrics_sample_timestamp_seconds > 90` or the
  timestamp is zero. A failed sample retains its prior values and timestamp and
  increments `durable_metrics_sample_errors_total`; it does not report fake zeros.
- On each `all`, `control`, or `network` replica, `network_owner_lease_valid` must
  be one while ready. Its five fixed-label gauges include monotonic confirmation
  age, the last confirmation's Unix timestamp, the ten-second proof lifetime,
  and the last successful probe duration. The dedicated PostgreSQL session is
  checked every three seconds with a two-second budget, including the exact
  advisory-lock identity. Proof is dated from query start; an expired proof
  cannot be renewed by a late response. Wall-clock adjustments do not extend it.
  Alert on age above six seconds, invalid proof, readiness failure or a missing
  scrape target. Non-owner roles report zero validity and timestamp. Gauges reset
  at process restart; do not sum them across replicas or interpret them as VPN
  route/worker-session readiness. Route withdrawal and external reconnect timing
  require their separate lifecycle checks.

Start with alerts for readiness failure, sustained pool exhaustion, an increasing
checker timeout/no-runway rate, or control-job failures. Choose latency thresholds
from the event's tick budget and measured baseline; a single universal threshold
does not describe all deployments. Monitor process restarts alongside counter rates.

The `metrics`/`metrics-exporter-prometheus` combination is a reasonable option when
dynamic instrumentation or third-party recorder integration is needed. This
exporter reuses the platform's existing histogram buckets and counters to preserve
the admin contract and avoid two recorders on each hot path. That choice is not a
claim of a measured performance advantage over those libraries.
