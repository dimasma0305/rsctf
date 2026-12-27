# Backend ownership and discovery

Read [architecture-data.md](architecture-data.md) before backend changes and
[performance-load.md](performance-load.md) for hot reads or resource changes.

## Composition and route lookup

| Layer | Entry point | What it owns |
| --- | --- | --- |
| Process startup | [src/main.rs](../../../../src/main.rs), [src/startup_policy.rs](../../../../src/startup_policy.rs) | Configuration, migrations, adapters, role selection, worker supervision/drain |
| Dependency composition | [src/app_state.rs](../../../../src/app_state.rs) | Shared database, cache, token, storage, runtime and registry handles |
| HTTP composition | [src/server.rs](../../../../src/server.rs) | Public/web/stateful/health routers, middleware order, static SPA fallback |
| Controller roots | [src/controllers/mod.rs](../../../../src/controllers/mod.rs) | Account/team/info/OAuth/assets/exercise plus player/admin/editor roots |
| Player registration | [src/controllers/game/routes.rs](../../../../src/controllers/game/routes.rs), [src/controllers/game/ad/mod.rs](../../../../src/controllers/game/ad/mod.rs), [src/controllers/game/koth/routes.rs](../../../../src/controllers/game/koth/routes.rs) | Base player API and format-specific routes |
| Admin/editor registration | [src/controllers/admin/mod.rs](../../../../src/controllers/admin/mod.rs), [src/controllers/edit/mod.rs](../../../../src/controllers/edit/mod.rs) | Platform administration and organizer operations |
| Live hubs | [src/hubs/mod.rs](../../../../src/hubs/mod.rs), [src/hubs/signalr.rs](../../../../src/hubs/signalr.rs) | Admin, user, attack, monitor, container-exec transports |

Find the literal path first; inspect surrounding method registrations and router
merges before choosing a handler. String search includes aliases/tests and cannot
prove that a route is mounted on a particular role.

```sh
rg -n '"/(api|hub|healthz|livez)' src/server.rs src/controllers src/hubs
rg -n '\.route\(|\.nest\(|\.merge\(' src/server.rs src/controllers src/hubs
rg -n 'pub (async )?fn|pub\(crate\) (async )?fn' src/services/ad
```

Use [web/src/Api.ts](../../../../web/src/Api.ts) to find callers and expected wire shapes, then confirm
against Rust handlers/DTOs. The incremental Utoipa pipeline covers durable job
reads and cancellation; see [API contract](../../../../docs/deploy/api-contract.md).
It does not yet cover the whole legacy client.

## Domain services

Native failure grouping, bounded ingestion, retention and feedback are owned by
[error_inbox](../../../../src/services/error_inbox/). The
[browser reporting controller](../../../../src/controllers/error_reports.rs) and
[admin inbox controller](../../../../src/controllers/admin/errors.rs) enforce
closed payloads, session ownership and administrator access. HTTP regressions
live beside the reporting controller; service regressions use real PostgreSQL.
The [trace fields](../../../../src/services/error_inbox/trace.rs) are bounded
per occurrence. [Source ID lookup](../../../../scripts/resolve-error-site.py)
works locally against the matching commit without sending raw paths to the inbox.
The [browser frame resolver](../../../../src/services/error_inbox/ui_traces.rs)
uses a private release index in the queue writer. Source fields come exclusively
from that index and stay in the administrator occurrence detail.
The [player report handler](../../../../src/controllers/game/challenge_report.rs)
uses [challenge reporting](../../../../src/services/error_inbox/challenge.rs)
to save one occurrence and its feedback under the [live play authorization fence](../../../../src/services/play_scope.rs).

For the complete cheat-rule capability inventory and evidence pipeline, use the
[cheat-detection map](cheat-detection-map.md). Operational metrics and global
honeypot telemetry have separate owners and do not establish cheating.

| Responsibility | Owning implementation |
| --- | --- |
| Competition engine, flags, checker sandbox | [src/services/ad/engine/](../../../../src/services/ad/engine/); compatibility aliases `services::ad_engine` resolve through [src/services/mod.rs](../../../../src/services/mod.rs) |
| A&D scoring, roster, resets, snapshots | [src/services/ad/scoring/](../../../../src/services/ad/scoring/), [src/services/ad/roster.rs](../../../../src/services/ad/roster.rs), [src/services/ad/reset.rs](../../../../src/services/ad/reset.rs), [src/services/ad/snapshots.rs](../../../../src/services/ad/snapshots.rs) |
| Interrupted service replacement and SLA exclusions | [Reset recovery](../../../../src/services/ad/reset/recovery.rs), [round preparation](../../../../src/services/ad/engine/rounds.rs), [capture teardown](../../../../src/services/traffic/capture/teardown.rs), [job claims](../../../../src/services/control_jobs.rs) |
| Single-round SLA review | [Organizer authorization and audit](../../../../src/services/ad/review/mod.rs), [eligibility](../../../../src/services/ad/review/sla_evidence.sql), [recovery credit](../../../../src/services/ad/scoring/evidence.rs), [standings and reversal tests](../../../../src/controllers/edit/ad/state_tests.rs) |
| KotH policy, callbacks and capability authentication | [src/controllers/game/koth/](../../../../src/controllers/game/koth/), [src/services/ad/koth_api_capability.rs](../../../../src/services/ad/koth_api_capability.rs), [src/services/ad/koth_capability_cache.rs](../../../../src/services/ad/koth_capability_cache.rs), [src/services/ad/koth_reporter.rs](../../../../src/services/ad/koth_reporter.rs) |
| Challenge lifecycle and runtime policy | [src/services/container.rs](../../../../src/services/container.rs), [src/services/challenge_workloads.rs](../../../../src/services/challenge_workloads.rs), [src/services/container_policy.rs](../../../../src/services/container_policy.rs) |
| Durable jobs and mutation receipts | [src/services/control_jobs.rs](../../../../src/services/control_jobs.rs), [src/services/control_jobs/](../../../../src/services/control_jobs/), [src/services/mutation_operations.rs](../../../../src/services/mutation_operations.rs), [src/services/mutation_retention.rs](../../../../src/services/mutation_retention.rs), [src/services/mutation_retention/](../../../../src/services/mutation_retention/) |
| Repositories, checker publication, image preflight | [src/services/git_sync/](../../../../src/services/git_sync/), [src/services/repo_binding_scheduler.rs](../../../../src/services/repo_binding_scheduler.rs), [src/services/image_preflight/](../../../../src/services/image_preflight/) |
| Notifications and commit-to-live delivery | [src/services/event_bus.rs](../../../../src/services/event_bus.rs), [src/services/feed_publication.rs](../../../../src/services/feed_publication.rs), [src/services/game_event_feed.rs](../../../../src/services/game_event_feed.rs), [src/services/submission_feed.rs](../../../../src/services/submission_feed.rs), [src/services/notice_delivery.rs](../../../../src/services/notice_delivery.rs) |
| Mail, webhooks, donations | [src/services/mail_outbox.rs](../../../../src/services/mail_outbox.rs), [src/services/mail.rs](../../../../src/services/mail.rs), [src/services/discord_webhook.rs](../../../../src/services/discord_webhook.rs), [src/services/donations/](../../../../src/services/donations/) |
| Identity observations, suspicion, evidence | [src/services/anti_cheat.rs](../../../../src/services/anti_cheat.rs), [src/services/anti_cheat/](../../../../src/services/anti_cheat/), [src/services/suspicion/](../../../../src/services/suspicion/), [src/services/participation_evidence.rs](../../../../src/services/participation_evidence.rs) |
| Event security, honeypots, flag egress | [src/services/event_security/](../../../../src/services/event_security/), [src/services/honeypot_telemetry.rs](../../../../src/services/honeypot_telemetry.rs), [src/services/flag_egress_feed.rs](../../../../src/services/flag_egress_feed.rs), [src/bin/rsctf-event-sensor.rs](../../../../src/bin/rsctf-event-sensor.rs) |
| Health, metrics, audit | [src/services/health.rs](../../../../src/services/health.rs), [src/services/observability.rs](../../../../src/services/observability.rs), [src/services/audit.rs](../../../../src/services/audit.rs), [src/controllers/admin/realtime.rs](../../../../src/controllers/admin/realtime.rs) |

Shared lifecycle operations are extracted into these application services.
Controllers still own HTTP adaptation and some orchestration; follow actual callers.

| Responsibility | Owning implementation |
| --- | --- |
| API contract and metrics endpoints | [api_contract](../../../../src/controllers/api_contract.rs), [metrics](../../../../src/controllers/metrics.rs) |
| Challenge editing and builds | [bulk_challenges](../../../../src/services/bulk_challenges.rs), [challenge_builds](../../../../src/services/challenge_builds/), [challenge_lifecycle](../../../../src/services/challenge_lifecycle.rs), [challenge_mutations](../../../../src/services/challenge_mutations.rs), [workload_rollouts](../../../../src/services/workload_rollouts.rs) |
| Player and exercise runtime lifecycle | [player_containers](../../../../src/services/player_containers.rs), [exercise_containers](../../../../src/services/exercise_containers.rs), [container_teardown](../../../../src/services/container_teardown.rs), [deletion_locks](../../../../src/services/deletion_locks.rs) |
| Concurrent shared opens | [Owner observations](../../../../src/services/player_containers/operations_shared.rs), [lease and live authorization](../../../../src/services/player_containers/shared.rs), [fixed-rate gate](../../../../tests/load/shared-open.mjs) |
| Authorization and team effects | [game_authorization](../../../../src/services/game_authorization.rs), [team_effects](../../../../src/services/team_effects.rs), [team_invites](../../../../src/services/team_invites.rs) |
| Organizer preview lifecycle | [Publication](../../../../src/services/player_containers/publication.rs), [reaper](../../../../src/services/player_containers/reaping.rs), [finalization](../../../../src/services/challenge_lifecycle/preview.rs), [PostgreSQL regression](../../../../src/services/challenge_lifecycle/preview/tests.rs) |
| Team profiles, membership and removal | [Roster transaction](../../../../src/services/team_mutations.rs), [scoring and lock policy](../../../../src/services/team_mutations/roster_policy.rs), [removal and revocation](../../../../src/services/team_mutations/removal.rs), [BYOC download gate](../../../../src/controllers/game/ad/byoc.rs), [lease regression](../../../../src/services/team_mutations/removal/tests.rs), [single-connection regressions](../../../../src/controllers/team/revocation_tests.rs) |
| Invalidation and configuration effects | [asset_invalidation](../../../../src/services/asset_invalidation.rs), [game_cache](../../../../src/services/game_cache.rs), [scoreboard_invalidation](../../../../src/services/scoreboard_invalidation.rs), [configuration_effects](../../../../src/services/configuration_effects.rs) |
| Repository operations | [repository_bindings](../../../../src/services/repository_bindings.rs), [repository_push](../../../../src/services/repository_push.rs) |
| Live repository sync | [Scan](../../../../src/services/repository_bindings.rs), [staged builds](../../../../src/services/challenge_builds/repository.rs), [handouts](../../../../src/services/git_sync/live_content.rs), [running instances](../../../../src/services/repository_bindings/live_rollout.rs), [round boundaries](../../../../src/services/ad/maintenance/repository.rs), [PostgreSQL regressions](../../../../src/services/git_sync/tests/live_images.rs), [browser checks](../../../../web/e2e/repository-live-sync.spec.mjs) |
| Checkout publication and disk recovery | [staging and validation](../../../../src/services/git_sync/git_staging.rs), [owned workspaces and reservations](../../../../src/services/git_sync/git_workspace.rs), [Git subprocess cancellation](../../../../src/services/git_sync/git_process.rs); consumers retain the checkout fence or an immutable snapshot |
| Live A&D ZIP settings reconciliation | [admin preview/apply](../../../../src/controllers/admin/repo_bindings.rs), [validation and atomic publication](../../../../src/services/git_sync/patch_reconciliation/mod.rs), [PostgreSQL and API regressions](../../../../src/services/git_sync/patch_reconciliation/tests.rs) |
| Supervision and sampled operational state | [supervision](../../../../src/services/supervision.rs), [observability_state](../../../../src/services/observability_state.rs) |

## Data, authorization and wire contracts

| Concern | Start here |
| --- | --- |
| Pool creation, model connection and raw SQL | [src/extensions/database.rs](../../../../src/extensions/database.rs), [src/utils/database.rs](../../../../src/utils/database.rs), [src/app_state.rs](../../../../src/app_state.rs) |
| Entities grouped by domain | [src/models/data/mod.rs](../../../../src/models/data/mod.rs), [src/models/data/](../../../../src/models/data/) |
| Forward migrations and schema compatibility | [src/migrations/mod.rs](../../../../src/migrations/mod.rs), [src/migrations/](../../../../src/migrations/) |
| Environment, roles, validation | [src/models/internal/configs.rs](../../../../src/models/internal/configs.rs) |
| User/admin/monitor extraction | [src/middlewares/privilege_authentication.rs](../../../../src/middlewares/privilege_authentication.rs) |
| Admin role changes, recovery audit and first Super Admin | [account service](../../../../src/services/admin_accounts.rs), [operator bootstrap](../../../../scripts/bootstrap-super-admin.sql) |
| Team/game eligibility and lifecycle leases | [src/controllers/game/membership.rs](../../../../src/controllers/game/membership.rs), [src/controllers/game/play.rs](../../../../src/controllers/game/play.rs), [src/services/authorization_lease.rs](../../../../src/services/authorization_lease.rs) |
| Game writes and review | [Organizer authorization](../../../../src/services/game_authorization.rs), [game control](../../../../src/services/ad/engine/koth_auth.rs), [transition transactions](../../../../src/utils/single_flight.rs), [approval](../../../../src/controllers/edit/challenges/review.rs) and [repository removal](../../../../src/services/git_sync/repository.rs) |
| Established proxy, SSH and BYOC revocation | [Transactional triggers](../../../../src/migrations/m0412_session_authorization.sql), [replica reader](../../../../src/services/authorization_lease/changes.rs), [topic codes and expiry](../../../../src/services/authorization_lease/grant.rs), [proxy](../../../../src/controllers/proxy/session_lease.rs), [SSH](../../../../src/services/ad/ssh.rs), [worker assignment](../../../../src/services/ad/ssh/worker.rs), [BYOC](../../../../src/services/byoc_tunnel/authorization.rs). Match each new gate to a trigger and deadline. Only authoritative reads can renew access. |
| Cookies, CSRF, proxy trust and request admission | [src/controllers/oauth_response.rs](../../../../src/controllers/oauth_response.rs), [src/middlewares/request_security.rs](../../../../src/middlewares/request_security.rs), [src/middlewares/rate_limiter.rs](../../../../src/middlewares/rate_limiter.rs), [src/services/credential_admission.rs](../../../../src/services/credential_admission.rs) |
| DTO envelopes, errors, timestamps and enums | [src/utils/shared.rs](../../../../src/utils/shared.rs), [src/utils/error.rs](../../../../src/utils/error.rs), [src/utils/datetime.rs](../../../../src/utils/datetime.rs), [src/utils/enums.rs](../../../../src/utils/enums.rs) |
| Cache, coalescing, invalidation | [src/services/cache.rs](../../../../src/services/cache.rs), [src/services/cache/](../../../../src/services/cache/), [src/utils/single_flight.rs](../../../../src/utils/single_flight.rs), [src/controllers/game/scoreboard_page.rs](../../../../src/controllers/game/scoreboard_page.rs) |
| Bounded uploads, archives and blobs | [src/utils/upload.rs](../../../../src/utils/upload.rs), [src/utils/archive.rs](../../../../src/utils/archive.rs), [src/storage/](../../../../src/storage/), [src/services/blob_refs.rs](../../../../src/services/blob_refs.rs) |

Find test modules next to the owner: `mod tests`, `#[path]`, sibling
`*_tests.rs`, or subdirectory `tests.rs`. An ignored database test must be run
with a real disposable database and the correct filter; default unit success
alone does not cover it.

## Additional boundary owners

Public-page HTML metadata, robots policy and the bounded sitemap live in
[server/seo.rs](../../../../src/server/seo.rs). Its sibling
[PostgreSQL/HTTP tests](../../../../src/server/seo/tests.rs) cover hidden-event
removal, escaping, canonical origins, missing pages and private-route noindex.

Public avatars, posters and branding share bounded byte-based validation in
[public_image.rs](../../../../src/utils/public_image.rs). Extensionless public
downloads detect their passive image type through
[assets/public_media.rs](../../../../src/controllers/assets/public_media.rs).
The [discovery cache](../../../../src/controllers/assets/authorization.rs) stores
full identities in [bounded slots](../../../../src/services/asset_invalidation.rs).
Check the authoritative generation at lookup and around cache publication.
Only the discovery payload may use a replica's local tier. The
[exporter](../../../../src/services/observability/prometheus.rs) counts exact
hits, admitted discovery queries, retries and logical storage reads without
per-asset labels.
The [PostgreSQL and Redis regression](../../../../src/controllers/assets_cache_tests.rs)
covers collisions, expiration, connection loss and a generation change while
a second replica waits on PostgreSQL.
Accepted uploads are PNG, JPEG, GIF, WebP or ICO, at most 3 MiB, 4 megapixels and
4096 pixels per side; decoding runs outside Tokio with two concurrent slots.

These entry points complete the public module-family index; use their callers and
adjacent tests when a feature crosses admission, identity, export or telemetry.

| Responsibility | Owning implementation |
| --- | --- |
| Remaining HTTP boundaries | [src/controllers/event_security.rs](../../../../src/controllers/event_security.rs), [src/controllers/honeypot.rs](../../../../src/controllers/honeypot.rs), [src/controllers/proxy/](../../../../src/controllers/proxy/) |
| JWT, managed tokens, captcha and live roster | [src/services/token.rs](../../../../src/services/token.rs), [src/services/managed_api_token.rs](../../../../src/services/managed_api_token.rs), [src/services/captcha.rs](../../../../src/services/captcha.rs), [src/services/live_roster.rs](../../../../src/services/live_roster.rs) |
| Download, proxy and export admission | [src/services/asset_admission.rs](../../../../src/services/asset_admission.rs), [src/services/proxy_admission.rs](../../../../src/services/proxy_admission.rs), [src/services/bulk_export.rs](../../../../src/services/bulk_export.rs), [src/services/monitor_export.rs](../../../../src/services/monitor_export.rs) |
| Image identity, event configuration and admin retention | [src/services/challenge_images.rs](../../../../src/services/challenge_images.rs), [src/services/game_config.rs](../../../../src/services/game_config.rs), [src/services/admin_mutation_retention.rs](../../../../src/services/admin_mutation_retention.rs) |
| Artifact scanning and raw observation writers | [src/services/agent_artifacts/](../../../../src/services/agent_artifacts/), [src/services/flag_egress_observations.rs](../../../../src/services/flag_egress_observations.rs), [src/services/honeypot_listener.rs](../../../../src/services/honeypot_listener.rs) |
| Hub streams and connection admission | [src/hubs/admin.rs](../../../../src/hubs/admin.rs), [src/hubs/user.rs](../../../../src/hubs/user.rs), [src/hubs/attack.rs](../../../../src/hubs/attack.rs), [src/hubs/monitor.rs](../../../../src/hubs/monitor.rs), [src/hubs/admission.rs](../../../../src/hubs/admission.rs) |
| Storage interface | [src/storage/blob_storage.rs](../../../../src/storage/blob_storage.rs) |

## Existing libraries and primitives

Inspect [Cargo.toml](../../../../Cargo.toml) and the owning module before implementing a primitive:
Axum/Tower for HTTP/admission; Tokio for concurrency; SQLx through the existing
SeaORM pool for new SQL; Redis/TieredCache/SingleFlight for distributed cache
contracts; Moka for existing snapshot caches; Bollard and kube for runtimes;
object_store for S3; reqwest/lettre for HTTP/mail; Argon2/JWT/rustls for identity
and transport; zip/flate2 for archives. Preserve bounds, atomicity and security
semantics when benchmarking a replacement. See [runtime-map.md](runtime-map.md)
for agents, filesystem state, networking and deployment constraints.
