# Cheat detection and evidence

Start with the capability inventory, then trace the evidence producer, durable
record, evaluator, and report. A rule being listed or weighted does not mean it
runs. Use [security boundaries](security-boundaries.md) for authorization and
[checks](checks-map.md) for bounded commands and disposable fixtures.

## Distinguish the surfaces

| Surface | Actual purpose / owner |
| --- | --- |
| Source development | [Vite proxy](../../../../web/plugins/vite-honeypots.mjs) reads the Rust HTTP inventory for exact routes and development-only API aliases. [Proxy tests](../../../../tests/visual/dev-honeypot-proxy.test.mjs) cover routing and ordinary API traffic. |
| `GET /api/admin/honeypot-activity` | Platform admin only. [Read model](../../../../src/services/honeypot_telemetry/activity.rs), [Honeypot Activity tab](../../../../web/src/components/monitor/HoneypotActivity.tsx) and [history](../../../../web/src/components/monitor/HoneypotHistory.tsx). The 24-hour global estimates include the latest 50 active minutes. Pages of 20 show masked network hints and separate verified accounts, session context and anonymous visits. Current team names are context for verified users only. |
| Attribution | [Provenance](../../../../src/services/honeypot_telemetry/attribution.rs), [bucket identity](../../../../src/migrations/m0397_honeypot_attribution.rs), [cookie and persistence tests](../../../../src/services/honeypot_telemetry/tests.rs). Session-only visits never count as verified users or game participation. The optional development relay must overwrite the client address and use a loopback-only Vite listener. |
| `GET /metrics` | Authenticated Prometheus operational counters, not a cheat detector. [Handler](../../../../src/controllers/metrics.rs) requires an exact Bearer token configured by `RSCTF_METRICS_TOKEN` (at least 32 characters); missing/invalid configuration or credentials returns 401. [Exporter](../../../../src/services/observability.rs), [monitoring configuration](../../../../docs/deploy/monitoring.md). |
| `/api/admin/realtime/metrics` | Admin operational JSON metrics; [handler](../../../../src/controllers/admin/realtime.rs). Separate from game evidence and reports. |
| Global HTTP/TCP honeypots | [HTTP bait registration](../../../../src/controllers/honeypot.rs), [protocol listeners](../../../../src/services/honeypot_listener.rs), [bounded telemetry](../../../../src/services/honeypot_telemetry.rs). Global hits cannot establish a participation: they remain non-actionable audit aggregates, with no suspicion events. `/metrics` is not a bait route. |
| Game cheat reports / platform anti-cheat | [Game handlers](../../../../src/controllers/game/cheat.rs), [admin handlers](../../../../src/controllers/admin/anti_cheat.rs), [monitor UI](../../../../web/src/pages/games/%5Bid%5D/monitor/CheatCheck.tsx), [admin UI](../../../../web/src/pages/admin/anti-cheat.tsx). Read the mounted routes and extractors for permissions; a hidden UI is not authorization. |

## Complete rule inventory

These are the 40 stable wire codes in [SuspicionType](../../../../src/services/suspicion/mod.rs).
Execution status and format scope come from
[detector_capabilities](../../../../src/controllers/game/cheat_capabilities.rs).
Keep this table aligned with both sources; it describes implementation, not proof
that an evaluator ran in a particular deployment. Thresholds, weights, caps, and
suppression rules stay in their source owners rather than being copied here.

| Status / scope | Codes | Evaluation owner |
| --- | --- | --- |
| Active / Jeopardy | `StolenFlag` | [Submission detectors](../../../../src/services/suspicion/detectors.rs); immutable grading-time `CheatInfo`, not mutable current flags. A&D stealing is part of normal gameplay. |
| Background / all games | `SharedIP`, `SharedFingerprint`, `FingerprintChurn`, `IpChurn`, `UnknownIP`, `CrossTeamIP`, `SubnetOverlap`, `SessionConcurrency` | [Identity correlation](../../../../src/services/suspicion/correlation.rs) and its [incremental evaluator](../../../../src/services/suspicion/correlation/incremental.rs). |
| Background / Jeopardy | `Hoarding`, `Burst`, `HighWrongRate`, `ZeroWrongAttempts`, `AutomatedPattern`, `FirstBloodAnomaly` | [Submission detectors](../../../../src/services/suspicion/detectors.rs) and [abnormal-solve checks](../../../../src/services/suspicion/cheat_checks.rs). |
| Background / Jeopardy | `SequenceSimilarity`, `SolutionRelay`, `AdaptiveFastSolve` | [Cheat-stat analysis](../../../../src/services/suspicion/cheat_stat.rs). |
| Background / Jeopardy containers | `CrossTeamContainerAccess`, `DelayedSolveSubmission`, `InstantSubmitAfterAccess`, `AccessIpMismatchAtSubmission` | [Proxy access incidents](../../../../src/controllers/proxy/access_log.rs) and [container-access correlation](../../../../src/services/suspicion/container_access.rs). |
| Background / Jeopardy | `AgentArtifact`, `AiDeclarationContradiction` | [Artifact scanning and recording](../../../../src/services/agent_artifacts/); bounded solver/writeup inspection and challenge-scoped disclosure correlation. |
| Telemetry only / Jeopardy | `NoDownload`, `FastSolve-Open`, `FastSolve-Download`, `DirectedSolving`, `WrongFlagLeakage` | [Capability contract](../../../../src/controllers/game/cheat_capabilities.rs). No production suspicion event is emitted for these codes. |
| Telemetry only / Jeopardy containers | `NoContainer`, `FastSolve-Container`, `SubmitterNeverAccessedContainer`, `FlagEgress` | [Capability contract](../../../../src/controllers/game/cheat_capabilities.rs), [access correlation](../../../../src/services/suspicion/container_access.rs), [flag observations](../../../../src/services/flag_egress_observations.rs). |
| Telemetry only / all games or platform | `ClusteredRegistration` (all games); `HoneypotHit`, `HoneypotProtocolHit`, `HoneypotChain` (platform) | [Capability contract](../../../../src/controllers/game/cheat_capabilities.rs), [honeypot handoff](../../../../src/services/suspicion/honeypot.rs). |
| Unimplemented / Jeopardy | `TokenAbuse`, `CollusionGroup`, `HoneypotCanaryFlag` | Stable compatibility codes; no production detector is wired. Do not infer functionality from their names or default weights. |

## Evidence, prevention, and review owners

| Concern | Follow these owners |
| --- | --- |
| Admission, fingerprints, identity blocks, exemptions | [Anti-cheat service](../../../../src/services/anti_cheat.rs), [policy/account/roster helpers](../../../../src/services/anti_cheat/), [browser fingerprint](../../../../web/src/utils/BrowserFingerprint.ts), [identity probe](../../../../web/src/utils/FingerprintProbe.ts). Admission restrictions and suspicion scores are different mechanisms. |
| Historical attribution | [Participation evidence](../../../../src/services/participation_evidence.rs), [identity correlation](../../../../src/services/suspicion/correlation.rs). Use durable user/participation IDs, observation time, and temporal exemptions; current membership/account fields must not rewrite event history. |
| Durable evaluation and report freshness | [Outbox](../../../../src/services/suspicion/outbox.rs), [reconciliation](../../../../src/services/suspicion/reconciliation.rs), [schedule/finalization](../../../../src/services/suspicion/schedule.rs), [report freshness](../../../../src/controllers/game/cheat_freshness.rs), [runtime registration](../../../../src/runtime_workers.rs). Inspect leases, source watermarks, finalization barriers, and the deployed consumer role. |
| Suspicion score versus reviewed findings | [Tiered scoring](../../../../src/services/suspicion/scoring.rs), [defaults/caps](../../../../src/services/suspicion/mod.rs), [event-security fusion](../../../../src/services/event_security/fusion.rs), [review/purge/override actions](../../../../src/controllers/admin/anti_cheat.rs). Neither a score nor reviewer confirmation is a certainty percentage. |
| Event VPN gate and optional telemetry | [Policy/proof/peer services](../../../../src/services/event_security/), [organizer controls](../../../../src/controllers/edit/event_security.rs), [machine ingestion](../../../../src/controllers/event_security.rs), [sensor](../../../../src/bin/rsctf-event-sensor.rs), [operator guide](../../../../docs/organizers/event-security.md). Player transport, website/API proof, and each sensor category are independently configured. |
| Real flag transport | [Pattern feed](../../../../src/services/flag_egress_feed.rs), [observations](../../../../src/services/flag_egress_observations.rs), [admin API](../../../../src/controllers/admin/flag_egress.rs), [fusion](../../../../src/services/event_security/fusion.rs). Network observations are context; canonical foreign-flag submission is separate evidence. |
| Per-participation variants and solve receipts | [Variants](../../../../src/services/event_security/variants.rs), [receipts](../../../../src/services/event_security/receipts.rs), [challenge policy](../../../../src/services/event_security/challenge_policy.rs). Opt-in Jeopardy provenance/prevention, not an AI detector. |
| AI disclosure, solver uploads, writeups | [Disclosure service](../../../../src/services/ai_chat_links.rs), [solver API](../../../../src/controllers/game/solver_uploads.rs), [writeup API](../../../../src/controllers/game/writeup.rs), [artifact scanner](../../../../src/services/agent_artifacts/), [organizer guide](../../../../docs/organizers/games.md). Stored chat links are not fetched or verified; artifact signatures are not general AI authorship detection. |
| Report detail, comparison, live updates | [Evidence sources](../../../../src/controllers/game/cheat_evidence_sources.rs), [evidence API](../../../../src/controllers/game/cheat_evidence.rs), [comparison](../../../../src/controllers/game/cheat_compare.rs), [report hook](../../../../web/src/hooks/useAntiCheatReport.ts), [incident feed](../../../../web/src/hooks/useCheatIncidentFeed.ts). |
| Captures, export, retention | [Traffic ownership](../../../../src/services/traffic/), [monitor export](../../../../src/services/monitor_export.rs), [mutation retention](../../../../src/services/mutation_retention/), [runtime state map](runtime-map.md). Raw capture, aggregate telemetry, audit findings, and exported evidence have different retention boundaries. |

The suspicion ledger and event-security findings are distinct records. Network
context (AI-provider DNS, hosting source, endpoint changes, flag transport) must
not become automatic proof. Missing telemetry is not proof of absence or guilt.
Respect `[start, end)` competitive windows, immutable submission/container
snapshots, idempotent evidence keys, append-only reviews, and bounded collection.
Consult the [event-security guide](../../../../docs/organizers/event-security.md)
for visibility limits and privacy guarantees of each sensor; do not generalize
those guarantees to separately configured packet captures or uploads.

## Verification routes

| Change | Focused evidence to run |
| --- | --- |
| Metrics or bait attribution | [Metrics HTTP tests](../../../../src/controllers/metrics/http_tests.rs), inline [HTTP honeypot tests](../../../../src/controllers/honeypot.rs), [telemetry bounds](../../../../src/services/honeypot_telemetry/bounds.rs). |
| Admission / historical identity | [Anti-cheat DB tests](../../../../src/services/anti_cheat/db_tests.rs), [auth races](../../../../src/services/anti_cheat/auth_race_tests.rs), [exemptions](../../../../src/services/anti_cheat/exemption_tests.rs), [correlation tests](../../../../src/services/suspicion/correlation_tests.rs). |
| Detectors, replay, finalization | [Detector tests](../../../../src/services/suspicion/detectors_tests.rs), [replay regressions](../../../../src/services/suspicion/detectors_tests/reconciliation_replay.rs), [outbox tests](../../../../src/services/suspicion/outbox_tests.rs), [schedule tests](../../../../src/services/suspicion/schedule_tests.rs), [capability tests](../../../../src/controllers/game/cheat_capabilities.rs). |
| Event security, artifacts, report access | [Telemetry PostgreSQL tests](../../../../src/services/event_security/telemetry_pg_tests.rs), [peer PostgreSQL tests](../../../../src/services/event_security/peer_pg_tests.rs), [artifact tests](../../../../src/services/agent_artifacts/tests.rs), [evidence tests](../../../../src/controllers/game/cheat_evidence_tests.rs), [report tests](../../../../src/controllers/game/cheat_tests.rs). |
| End-to-end acceptance and bounded load | [Cheat acceptance](../../../../tests/load/cheat-acceptance.mjs), [reconciliation load](../../../../tests/load/anticheat-reconciliation.mjs), [monitor inventory](../../../../tests/load/monitor-evidence-inventory.mjs), [harness setup](../../../../tests/load/README.md). Use disposable events and inspect mutation/cleanup defaults first. |

Report actual executed checks and environment separately from source coverage.
An empty report with a stale consumer or an unimplemented rule is not a clean
bill of health. For a detection change, verify a positive incident, a legitimate
lookalike, wrong-event access, replay/idempotency, and historical stability at the
owning layer; add runtime/load evidence when collection or scheduling changes.
