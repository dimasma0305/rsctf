# Application navigation

Use the feature table to find an owner or the symptom table to trace a failure.
Paths are relative to the current checkout.

See [navigation-effectiveness.md](navigation-effectiveness.md) for coverage,
lookup measurements, reproduction and limitations.

## Choose a feature

Browser URLs are navigation examples, not a backend authorization policy.
API paths and parameter names must be read
from the router: browser `/games/:id` usually calls singular `/api/game/{id}`.

| Feature / user intent | Frontend entry | API / backend entry |
| --- | --- | --- |
| Reset, restore or resume challenge scoring and change type | [Scoring & type](../../../../web/src/components/admin/ChallengeControl.tsx), [organizer guide](../../../../docs/organizers/challenges.md) | [Admin preview and apply](../../../../src/controllers/edit/games/challenge_control.rs), [decision history and policies](../../../../src/services/challenge_scoring.rs), [Overall projection](../../../../src/controllers/game/combined_scoreboard/control.rs) |
| A&D submission identity and first blood | [Token choice](../../../../web/src/components/AdGuideModal.tsx), [team and player standings](../../../../web/src/components/FirstBloodStandings.tsx) | [Personal credentials](../../../../src/services/ad/api_token.rs), [batch verdicts](../../../../src/controllers/game/ad/attribution.rs), [first blood](../../../../src/services/first_blood.rs), [combined standings](../../../../src/controllers/game/combined_scoreboard/recognition.rs), [migration 0414](../../../../src/migrations/m0414_submission_credit.sql) |
| Home, event discovery, recent events | [Home](../../../../web/src/pages/Index.tsx), [event catalog](../../../../web/src/pages/games/Index.tsx) | [src/controllers/info.rs](../../../../src/controllers/info.rs), [src/controllers/game/catalog.rs](../../../../src/controllers/game/catalog.rs) |
| Login, registration, confirmation, password reset, profile | [account pages](../../../../web/src/pages/account/) | [src/controllers/account/](../../../../src/controllers/account/), [src/models/request/account.rs](../../../../src/models/request/account.rs) |
| Discord / OAuth callback and session cookies | [web/src/components/OAuthButtons.tsx](../../../../web/src/components/OAuthButtons.tsx), [web/src/utils/CompleteSignIn.ts](../../../../web/src/utils/CompleteSignIn.ts) | [src/controllers/oauth.rs](../../../../src/controllers/oauth.rs), [src/controllers/oauth_response.rs](../../../../src/controllers/oauth_response.rs) |
| Teams, invitations, joining/leaving an event | [web/src/pages/Teams.tsx](../../../../web/src/pages/Teams.tsx), [web/src/components/TeamJoinModal.tsx](../../../../web/src/components/TeamJoinModal.tsx), [web/src/components/GameJoinModal.tsx](../../../../web/src/components/GameJoinModal.tsx) | [src/controllers/team/](../../../../src/controllers/team/), [src/controllers/game/membership.rs](../../../../src/controllers/game/membership.rs), [src/controllers/game/participation_review.rs](../../../../src/controllers/game/participation_review.rs) |
| Challenge catalog, details, hints, solvers | [web/src/pages/challenges/Index.tsx](../../../../web/src/pages/challenges/Index.tsx), [web/src/pages/games/[id]/Challenges.tsx](../../../../web/src/pages/games/%5Bid%5D/Challenges.tsx), [web/src/components/GameChallengeModal.tsx](../../../../web/src/components/GameChallengeModal.tsx) | [src/controllers/game/play.rs](../../../../src/controllers/game/play.rs), [src/controllers/game/catalog.rs](../../../../src/controllers/game/catalog.rs), [src/controllers/game/routes.rs](../../../../src/controllers/game/routes.rs) |
| Jeopardy flag submission and verdict | [web/src/pages/games/[id]/submit.tsx](../../../../web/src/pages/games/%5Bid%5D/submit.tsx), [web/src/components/FlagVerdictOverlay.tsx](../../../../web/src/components/FlagVerdictOverlay.tsx) | [src/controllers/game/submit.rs](../../../../src/controllers/game/submit.rs), [src/controllers/game/submit/](../../../../src/controllers/game/submit/) |
| Scoreboards, standings pages, freeze, CTFtime, Overall | [web/src/pages/games/[id]/Scoreboard.tsx](../../../../web/src/pages/games/%5Bid%5D/Scoreboard.tsx), [web/src/hooks/useScoreboardPage.ts](../../../../web/src/hooks/useScoreboardPage.ts) | [src/controllers/game/scoreboard_page.rs](../../../../src/controllers/game/scoreboard_page.rs), [src/controllers/game/scoreboard/](../../../../src/controllers/game/scoreboard/), [src/controllers/game/combined_scoreboard.rs](../../../../src/controllers/game/combined_scoreboard.rs) |
| Arena, globe, spectator alerts and preview | [Attack.tsx](../../../../web/src/pages/games/%5Bid%5D/Attack.tsx), [impact physics](../../../../web/src/pages/games/%5Bid%5D/arenaImpactPhysics.ts), [First Blood glass](../../../../web/src/pages/games/%5Bid%5D/arenaFracture.ts), [preview controls](../../../../web/src/pages/games/%5Bid%5D/arenaPreview.ts), [web/src/pages/games/[id]/arenaSceneModel.ts](../../../../web/src/pages/games/%5Bid%5D/arenaSceneModel.ts) | [src/controllers/game/ad/](../../../../src/controllers/game/ad/), [src/controllers/game/koth/](../../../../src/controllers/game/koth/), [src/controllers/game/play.rs](../../../../src/controllers/game/play.rs) |
| Live Jeopardy bonus removal | [Super Admin preview](../../../../web/src/components/admin/RemoveBloodBonus.tsx) | [Preview and confirmation](../../../../src/controllers/edit/games/bonus.rs), [score projection](../../../../src/controllers/game/combined_scoreboard/bonus.rs) |
| Team SSH unlock status | [Flag form and timer](../../../../web/src/components/competition/AdSshProof.tsx) | [State read](../../../../src/controllers/game/ad/state_tail.rs), [shared gate](../../../../src/services/ad/ssh/recent_flag_gate.sql) |
| A&D Ops reset jobs and completion history | [AdResetHistory.tsx](../../../../web/src/components/admin/AdResetHistory.tsx) | [Editor](../../../../src/controllers/edit/control_jobs.rs), [reset receipts](../../../../src/services/control_jobs/reset_history.rs) |
| A&D ZIP and SSH patching, source history, worker flag delivery | [Patch and delivery map](ad-patch-map.md) | [Player patch routes](../../../../src/controllers/game/ad/patch_preview.rs) |
| Apply live repository ZIP settings while scoring is locked | [Backend owners](backend-map.md) | [Admin reconciliation](../../../../src/services/git_sync/patch_reconciliation/mod.rs) |
| Poll repositories during play, rebuild changed images and roll out running services | [Repository Bindings](../../../../web/src/pages/admin/repo-bindings.tsx) | [Scheduler](../../../../src/services/repo_binding_scheduler.rs), [snapshot import](../../../../src/services/git_sync/binding.rs), [Jeopardy rollout](../../../../src/services/repository_bindings/live_rollout.rs), [A&D and KoTH boundaries](../../../../src/services/ad/maintenance/repository.rs) |
| A&D state, targets, resets, flag delivery, scoring | [web/src/pages/games/[id]/Attack.tsx](../../../../web/src/pages/games/%5Bid%5D/Attack.tsx), [web/src/components/AdChallengePanel.tsx](../../../../web/src/components/AdChallengePanel.tsx) | [src/controllers/game/ad/](../../../../src/controllers/game/ad/), [src/services/ad/engine/](../../../../src/services/ad/engine/), [src/services/ad/scoring/](../../../../src/services/ad/scoring/) |
| KotH capture, API observers, cycles, scoring | [web/src/components/KothChallengePanel.tsx](../../../../web/src/components/KothChallengePanel.tsx), [web/src/pages/games/[id]/kothCapture.ts](../../../../web/src/pages/games/%5Bid%5D/kothCapture.ts) | [src/controllers/game/koth/](../../../../src/controllers/game/koth/), [src/services/ad/engine/koth_cycle/](../../../../src/services/ad/engine/koth_cycle/) |
| Live A&D/KotH operational edits | [CompetitionMaintenancePanel.tsx](../../../../web/src/components/admin/CompetitionMaintenancePanel.tsx), [live maintenance guide](../../../../docs/organizers/live-maintenance.md) | [maintenance controller](../../../../src/controllers/edit/ad/maintenance.rs), [maintenance service](../../../../src/services/ad/maintenance.rs); PostgreSQL fences/history tests, [runtime profile browser journey](../../../../tests/visual/runtime-profiles.mjs), [fixed-rate status polling](../../../../tests/load/competition-maintenance.mjs) |
| Challenge containers, terminal, exercise | [web/src/components/InstanceEntry.tsx](../../../../web/src/components/InstanceEntry.tsx), [web/src/components/WsrxManager.tsx](../../../../web/src/components/WsrxManager.tsx) | [src/controllers/game/containers/](../../../../src/controllers/game/containers/), [src/controllers/exercise/](../../../../src/controllers/exercise/), [src/hubs/container.rs](../../../../src/hubs/container.rs) |
| BYOC, VPN, SSH and player connections | [web/src/components/AdToolkitSections.tsx](../../../../web/src/components/AdToolkitSections.tsx) | [src/controllers/game/ad/byoc.rs](../../../../src/controllers/game/ad/byoc.rs), [src/services/byoc_tunnel/](../../../../src/services/byoc_tunnel/), [src/services/ad/vpn/](../../../../src/services/ad/vpn/), [src/services/ad/ssh.rs](../../../../src/services/ad/ssh.rs) |
| Traffic captures, inspection, downloads | [web/src/pages/games/[id]/monitor/Traffic.tsx](../../../../web/src/pages/games/%5Bid%5D/monitor/Traffic.tsx), [web/src/components/traffic/](../../../../web/src/components/traffic/) | [src/controllers/game/traffic.rs](../../../../src/controllers/game/traffic.rs), [src/services/traffic/](../../../../src/services/traffic/) |
| Anti-cheat, evidence, security sensors, flag egress | [web/src/pages/admin/anti-cheat.tsx](../../../../web/src/pages/admin/anti-cheat.tsx), [web/src/pages/games/[id]/monitor/CheatCheck.tsx](../../../../web/src/pages/games/%5Bid%5D/monitor/CheatCheck.tsx) | [src/services/anti_cheat/](../../../../src/services/anti_cheat/), [src/services/suspicion/](../../../../src/services/suspicion/), [src/services/event_security/](../../../../src/services/event_security/), [src/controllers/game/cheat.rs](../../../../src/controllers/game/cheat.rs) |
| AI chat links and solver uploads | [web/src/pages/games/[id]/monitor/ai-chats.tsx](../../../../web/src/pages/games/%5Bid%5D/monitor/ai-chats.tsx), [web/src/components/SolverUploadSection.tsx](../../../../web/src/components/SolverUploadSection.tsx) | [src/controllers/game/ai_chats.rs](../../../../src/controllers/game/ai_chats.rs), [src/controllers/game/solver_uploads.rs](../../../../src/controllers/game/solver_uploads.rs), [src/services/ai_chat_links.rs](../../../../src/services/ai_chat_links.rs) |
| Writeup upload, PDF viewing, grading | [web/src/components/WriteupSubmitModal.tsx](../../../../web/src/components/WriteupSubmitModal.tsx), [web/src/pages/admin/games/[id]/Writeups.tsx](../../../../web/src/pages/admin/games/%5Bid%5D/Writeups.tsx) | [src/controllers/game/writeup.rs](../../../../src/controllers/game/writeup.rs), [src/controllers/admin/writeup_grading.rs](../../../../src/controllers/admin/writeup_grading.rs) |
| Event configuration, divisions, managers, notices, reviews | [event administration pages](../../../../web/src/pages/admin/games/%5Bid%5D/) | [src/controllers/edit/games/](../../../../src/controllers/edit/games/), [src/controllers/edit/divisions.rs](../../../../src/controllers/edit/divisions.rs), [src/controllers/edit/notices.rs](../../../../src/controllers/edit/notices.rs), [src/controllers/edit/reviews.rs](../../../../src/controllers/edit/reviews.rs) |
| Challenge editing, flags, import/export, builds, preflight | [web/src/pages/admin/games/[id]/challenges/](../../../../web/src/pages/admin/games/%5Bid%5D/challenges/), [web/src/pages/admin/builds.tsx](../../../../web/src/pages/admin/builds.tsx) | [src/controllers/edit/challenges/](../../../../src/controllers/edit/challenges/), [src/controllers/edit/test_container/](../../../../src/controllers/edit/test_container/), [src/services/challenge_builds/](../../../../src/services/challenge_builds/), [src/controllers/edit/preflight.rs](../../../../src/controllers/edit/preflight.rs) |
| Repository bindings, scans, pushback, checker preparation | [web/src/pages/admin/repo-bindings.tsx](../../../../web/src/pages/admin/repo-bindings.tsx) | [src/controllers/admin/repo_bindings.rs](../../../../src/controllers/admin/repo_bindings.rs), [src/services/repo_binding_scheduler.rs](../../../../src/services/repo_binding_scheduler.rs), [src/services/git_sync/](../../../../src/services/git_sync/), [A&D starter ZIP](../../../../src/services/git_sync/patch_starter.rs) |
| Platform users, teams, imports, credential actions | [web/src/pages/admin/Users.tsx](../../../../web/src/pages/admin/Users.tsx), [web/src/pages/admin/Teams.tsx](../../../../web/src/pages/admin/Teams.tsx) | [src/controllers/admin/users.rs](../../../../src/controllers/admin/users.rs), [src/controllers/admin/teams.rs](../../../../src/controllers/admin/teams.rs), [src/controllers/admin/users_import_history.rs](../../../../src/controllers/admin/users_import_history.rs) |
| Platform settings, login policy, branding, integrations | [web/src/pages/admin/Settings.tsx](../../../../web/src/pages/admin/Settings.tsx), [web/src/hooks/useConfig.ts](../../../../web/src/hooks/useConfig.ts) | [src/controllers/admin/settings.rs](../../../../src/controllers/admin/settings.rs), [src/services/oauth_config.rs](../../../../src/services/oauth_config.rs), [src/services/settings_branding.rs](../../../../src/services/settings_branding.rs) |
| Runtime instances, worker enrollment and diagnostics | [web/src/pages/admin/Instances.tsx](../../../../web/src/pages/admin/Instances.tsx), [web/src/pages/admin/workers.tsx](../../../../web/src/pages/admin/workers.tsx) | [src/controllers/admin/instances.rs](../../../../src/controllers/admin/instances.rs), [container and hosted A&D inventory](../../../../src/services/container/instance_inventory.sql), [src/controllers/workers.rs](../../../../src/controllers/workers.rs), [src/services/worker/](../../../../src/services/worker/) |
| Admin dashboard, logs, metrics | [web/src/pages/admin/Dashboard.tsx](../../../../web/src/pages/admin/Dashboard.tsx), [web/src/pages/admin/Logs.tsx](../../../../web/src/pages/admin/Logs.tsx) | [src/controllers/admin/dashboard.rs](../../../../src/controllers/admin/dashboard.rs), [src/controllers/admin/logs.rs](../../../../src/controllers/admin/logs.rs), [src/controllers/admin/realtime.rs](../../../../src/controllers/admin/realtime.rs), [src/services/observability.rs](../../../../src/services/observability.rs) |
| Posts, About, guide, donations | [web/src/pages/posts/](../../../../web/src/pages/posts/), [web/src/pages/About.tsx](../../../../web/src/pages/About.tsx), [web/src/pages/guide/](../../../../web/src/pages/guide/), [web/src/pages/Donations.tsx](../../../../web/src/pages/Donations.tsx) | [src/controllers/info.rs](../../../../src/controllers/info.rs), [src/controllers/edit/posts.rs](../../../../src/controllers/edit/posts.rs), [src/controllers/donations.rs](../../../../src/controllers/donations.rs) |
| Assets, attachments, API tokens, image retention | [API client](../../../../web/src/Api.ts) | [src/controllers/assets.rs](../../../../src/controllers/assets.rs), [src/controllers/api_token.rs](../../../../src/controllers/api_token.rs), [src/services/image_storage.rs](../../../../src/services/image_storage.rs), [src/services/blob_refs.rs](../../../../src/services/blob_refs.rs) |

Static Jeopardy multi-flag progress is owned by
[static flag evidence](../../../../src/services/static_flags.rs), its
[eligible count query](../../../../src/services/static_flags/counts.sql), and
[progress arithmetic](../../../../src/utils/flag_progress.rs). The real submission,
freeze and concurrency regression is
[multi_flag_regression.rs](../../../../src/services/git_sync/tests/multi_flag_regression.rs).
Organizer detail projection is in
[challenge_detail.rs](../../../../src/controllers/edit/challenge_detail.rs), and
the shared score curves are in
[scoreboard/math.rs](../../../../src/controllers/game/scoreboard/math.rs).

For every row, continue to [frontend-map.md](frontend-map.md),
[backend-map.md](backend-map.md), [runtime-map.md](runtime-map.md), or
[checks-map.md](checks-map.md) for shared dependencies and verification.
For all cheat-rule statuses, evidence producers, review, and prevention controls,
use the [cheat-detection map](cheat-detection-map.md).

## Configuration and operator guides

Use these guides for supported behavior; confirm defaults and validation in the
linked implementation before changing a setting. Repository YAML, live database
settings, environment configuration, and deployed image identity are separate
authorities. A merged manifest does not prove a live setting was applied.

| Topic | Guide / implementation navigation |
| --- | --- |
| Local development and test setup | [Source development](../../../../docs/reference/source-development.md), [test environments](../../../../docs/reference/testing.md), [checks map](checks-map.md) |
| CLI service discovery, status, logs, restart and doctor | [CLI](../../../../scripts/manage.py), [providers](../../../../scripts/rsctf_services.py), [service profiles](../../../../docs/deploy/operations.md#installation-manifests), [regressions](../../../../scripts/test-manage.py) |
| Install, bootstrap admin, upgrade, backup/restore | [Installer](../../../../docs/reference/installer.md), [operations](../../../../docs/deploy/operations.md), [runtime map](runtime-map.md) |
| Environment, secrets, role and backend selection | [Configuration reference](../../../../docs/reference/configuration.md), [runtime profiles](../../../../docs/deploy/runtime-profiles.md), [runtime map](runtime-map.md) |
| Event rules, teams, divisions, monitoring | [Organizer game guide](../../../../docs/organizers/games.md), [live-event operations](../../../../docs/organizers/live-event.md), [cheat-detection map](cheat-detection-map.md) |
| Challenge YAML, repository sync, checker/build contracts | [Challenge schema](../../../../docs/organizers/challenges.md), [sample repository](../../../../docs/organizers/sample-repository.md), [backend owners](backend-map.md) |
| A&D ZIP/SSH policy, unlocks, activation/rollback, BYOC | [Patch map](ad-patch-map.md), [A&D handbook](../../../../docs/players/attack-defense.md), [BYOC SSH](../../../../docs/reference/byoc-ssh.md) |
| Jeopardy, A&D, KotH, and Overall scoring | [Jeopardy](../../../../docs/players/jeopardy.md), [A&D](../../../../docs/players/attack-defense.md), [KotH](../../../../docs/players/koth-scoring-handbook.md), [Overall](../../../../docs/players/overall-scoreboard.md); backend owners in the feature table |
| Live scoring lock and authorized maintenance | [Maintenance guide](../../../../docs/organizers/live-maintenance.md), [patch-only reconciliation](../../../../src/services/git_sync/patch_reconciliation/mod.rs); preserve services/history and use the supported admin API |
| Metrics, health, scaling, incident diagnosis | [Monitoring](../../../../docs/deploy/monitoring.md), [scaling](../../../../docs/deploy/scaling.md), [troubleshooting](../../../../docs/reference/troubleshooting.md), [runtime map](runtime-map.md) |
| UI/theme/accessibility and release workflow | [UI/UX standard](../../../../docs/reference/ui-ux.md), [frontend quality](frontend-quality.md), [checks](checks-map.md), [verification/release](verification-release.md) |

## Start from a symptom

For an `ERR-` reference, open the [error inbox](../../../../web/src/pages/admin/errors.tsx).
The [monitoring guide](../../../../docs/deploy/error-inbox.md) describes grouping,
capture scope, feedback access, sampling and retention bounds.
For browser positions, follow the [asset projection](../../../../web/src/utils/ErrorTelemetry.ts),
[private build index](../../../../web/plugins/vite-private-ui-traces.ts) and
[writer lookup](../../../../src/services/error_inbox/ui_traces.rs).

For security-sensitive changes, use the initial
[route → policy → regression index](security-boundaries.md). Its scope and missing
end-to-end evidence are explicit.

| Symptom | First trace | First useful check |
| --- | --- | --- |
| Discord returns to login; cookie absent | OAuth callback → response cookie helpers → proxy/cookie config → browser profile read | OAuth integration tests and account-access browser suite |
| Wrong account's data, stale modal, canceled request shows error | App's viewer/route boundary → SWR key/provider → owning hook | Cache/identity utility tests; account/team browser suites |
| Scoreboard stale or slow | Page hook → API page/full route → visibility/cache key → canonical SQL/rebuild | Scoreboard PostgreSQL integrity tests, then fixed-rate page harness |
| Import/build stays pending | Enqueue path → durable row/lease → actual role startup → runtime/image adapter | Worker startup tests and real queue/restart regression |
| Container exists but UI says failed | Operation ID → stored backend ID → adapter lookup/retry → response/cache invalidation | Real Docker retry/adoption test, not a mock-only status test |
| BYOC connects intermittently | Reverse-proxy stateful route → singleton owner → tunnel registry → revocation lease | BYOC lifecycle harness and role/readiness checks |
| UI works but API returns 401/403 | Authentication extractor → game/team membership and division/freeze policy | Real PostgreSQL negative-authorization test |
| Cheat report empty, stale, or unexpectedly scored | Capability status → immutable evidence → outbox/consumer → reconciliation watermark → report/fusion | [Detection owners and regressions](cheat-detection-map.md); distinguish telemetry-only and unimplemented codes |
| UI blank or controls unusable on mobile | Route → shared layout → error boundary → locale/theme/layout | Strict type/lint, focused browser fixture and Axe/overflow audit |
| Memory or disk grows | Active vs inactive client cache; L1/L2; retained blobs vs working captures/images/logs | Resource scenario in load README; measure before claiming savings |
| CI or release fails | Failing job + exact source SHA → local equivalent → CI planner/publication gate | Checks map; reproduce exact failing phase locally |

## Trace across layers

Normal read: generated browser route → page/component → hook → client/SWR →
Axum router → authentication/policy → controller/domain code → PostgreSQL/cache →
DTO/serialized body → viewer-scoped presentation.

Slow mutation: authorize request → durable operation/job where implemented →
eligible consumer/lease → runtime or repository work → durable receipt →
invalidation/live hint → status read. Docker uses direct runtime access by
default. [Control routing](../../../../docs/deploy/scaling.md#socket-free-web)
moves lifecycle HTTP handlers off web in the opt-in split Docker topology.

Live updates: commit authoritative state → feed/outbox or event bus → hub →
recovering frontend hook → API read/backfill. A browser fixture can prove rendering;
it cannot prove backend authorization, runtime connectivity, or durable recovery.

## Planned work

Check [TODO.md](../../../../TODO.md) and [IMPROVEMENTS.md](../../../../IMPROVEMENTS.md)
for open work. Verify implementation on the current branch and deployment against
the published digest.
