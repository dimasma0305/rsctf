# A&D patching and worker delivery

## Compare, build, and activate a revision

For a local A&D source ZIP comparison, [patch-preview](../../../../src/cli/patch_preview.rs)
uses the [patch manifest](../../../../src/services/ad/patches.rs) and the same validated
archive reader as Docker builds. The [archive tests](../../../../src/services/challenge_builds/archive_tests.rs)
cover Git tree compatibility, mode changes, and equivalent repackaging.
The [private SSH comparison](../../../../src/controllers/game/ad/patch_preview/ssh_comparison.rs)
compares one saved ZIP with the registered paths in the team's latest SSH observation.
The same CLI module exports a saved tree through `patch-context`. Its
[CLI regression](../../../../tests/rsctf_cli.rs) checks the generated tar and
empty output for stale or damaged input.
The [context regression](../../../../scripts/test-ad-patch-context.py) builds a
fixture from a Git-generated tree ID and verifies executable modes and output.
The [native coordinator](../../../../src/services/ad/patches/builds/mod.rs) claims
automatically queued revisions, reconstructs policy-checked source, and publishes
a verified candidate. Its [runner](../../../../src/services/ad/patches/builds/runner.rs)
uses a bounded, offline rootless BuildKit container with no host mounts or credentials.
The [starter resolver](../../../../src/services/ad/patches/builds/base.rs) checks local
Docker identity and ownership. Export uses the daemon's immutable image ID.
The verifier checks it against the original manifest or configuration digest
before converting a Docker schema 2 starter to OCI. Run `rsctf challenge patch-check PINNED_IMAGE`
on the build host to test verification, isolated compilation and import.
The [hosted ZIP regression](../../../../src/controllers/game/ad/player_native_patch_tests.rs)
exercises preview, save, native build, activation, the built-in checker and rollback.
It delays capture stop submission during rollback, waits for the same job to
queue with its pending stop request, then checks recovery after the owner returns.
The [OCI verifier](../../../../src/services/ad/patches/builds/oci.rs) binds
the approved base and rejects inconsistent OCI blobs, layer hashes and external descriptors.
Its [private spools](../../../../src/services/ad/patches/builds/spool.rs) stream image
transfers under the validated [resource budgets](../../../../src/services/ad/patches/builds/limits.rs).
The [large-image regressions](../../../../src/services/ad/patches/builds/size_tests.rs)
cover 1.3 GiB archives, expanded-layer limits, private-file cleanup, and persistence bounds.
The [native runtime regression](../../../../src/services/ad/patches/builds/runtime_tests.rs)
checks temporary build storage beyond the image-size estimate, real storage
exhaustion, and host-file, network, privileged-operation and wrong-base failures.
The [failure diagnostics](../../../../src/services/ad/patches/builds/diagnostics.rs)
accept only fixed stages and numeric filesystem counters, never compiler output.
The [Toolkit build control](../../../../web/src/components/competition/AdPatchBuildAction.tsx)
polls the [team-scoped build endpoint](../../../../src/controllers/game/ad/patch_preview/builds.rs).
The [HTTP regression](../../../../src/controllers/game/ad/patch_preview/tests/history/builds.rs)
covers automatic admission, ownership, replay, unlock revocation and explicit retries.
The [queue regressions](../../../../src/services/ad/patches/builds/tests.rs) cover
lease recovery, stale claims, transactional candidate retention and local image pins.
The [installer profile](../../../../deploy/apparmor/rsctf-patch-builder) scopes
AppArmor namespace permissions to the isolated runner.
The [private image export](../../../../scripts/ad-patch-builder/export.py) selects one service,
revision and build attempt. Its [PostgreSQL regressions](../../../../scripts/ad-patch-builder/test_export.py)
cover corruption, replacement during transfer and competing output files.
The [registry staging command](../../../../scripts/ad-patch-builder/stage.py)
transfers the same build to its private service repository and records the verified digest.
Its challenge watcher resumes pending transfers using the same eligibility and receipt checks.
The [TLS registry test](../../../../scripts/ad-patch-builder/test_stage_registry.py) uses a real native build output and PostgreSQL.
The [retention command](../../../../scripts/ad-patch-builder/retain.py) pins database-referenced
manifests before offline collection. The [collection regression](../../../../scripts/ad-patch-builder/test_retention.py)
pulls the retained images from the restarted registry and checks that an obsolete image was reclaimed.
It exercises the [Docker digest pull](../../../../src/services/container/docker/image.rs) with the platform's
registry-specific pull account on an empty runtime cache.
The [team activation endpoint](../../../../src/controllers/game/ad/patch_preview/activation.rs)
pins a staged candidate to the current service. The [real Docker regression](../../../../src/controllers/game/ad/player_activation_tests.rs)
checks withdrawal before retirement, request replay, flag delivery and registry identity.
The [failed-build regression](../../../../src/services/challenge_builds/archive_tests/failed_candidate.rs)
checks the Docker tag and the running service's data across an interrupted build,
candidate cleanup, and retry. The [Docker transport](../../../../src/services/challenge_builds/docker_io.rs)
builds an untagged image and publishes the tag after verifying the build receipt.

## Starter access, SSH, and public history

Hosted image replacement during live maintenance is coordinated by
[patch runtime plans](../../../../src/services/ad/maintenance/patch_images.rs).
The [generation migration](../../../../src/migrations/m0392_ad_patch_runtime_generations.rs)
fences candidate activation and queued reset jobs. The
[maintenance regressions](../../../../src/services/ad/maintenance/patch_image_tests.rs)
exercise two-service teardown failures, atomic pin publication, retries, retained
evidence and rejected starter-source changes against real PostgreSQL with an
injected runtime adapter. Native queue regressions separately verify new-base
claim inputs and candidate publication without executing BuildKit.
The [Docker maintenance regression](../../../../src/services/ad/maintenance/runtime_tests.rs)
retires two real services, provisions the new immutable base, resets one service,
checks flag delivery and completed-job replay, and preserves an unrelated container.
The architecture runtime CI job runs it with the static flag-service fixture.

The [starter ZIP editor](../../../../web/src/components/admin/AdPatchStarterInput.tsx)
sends an explicitly selected source archive to the [hosted challenge endpoint](../../../../src/controllers/edit/ad/patch_starter.rs).
The editor and [repository manifest](../../../../src/services/git_sync/manifest.rs) set separate
ZIP patch and starter download permissions. The [player source controller](../../../../src/controllers/game/ad/patch_preview.rs)
enforces both permissions and includes the direct and SSH recovery download checks.
The [patch unlock endpoint](../../../../src/controllers/game/ad/patch_preview/unlock.rs)
checks a recent flag from that team service separately from attack scoring.
The [development-only Playtest route](../../../../src/controllers/game/ad/patch_preview/playtest.rs)
uses a [scoped admin grant and audit receipt](../../../../src/services/ad/patches/playtest.rs)
for the Playtest captain on an explicitly configured development database.
The [grant regression](../../../../src/controllers/game/ad/patch_preview/tests/playtest_grant.rs)
covers scope, replay and a failed audit write. The [browser ZIP helper](../../../../web/src/components/competition/AdPlaytestPatch.ts)
adds one non-executable text file to the permitted starter before normal preview.
The [state query](../../../../src/controllers/game/ad/state_tail.rs) withholds the
team flag until the ZIP unlock. The [worker eligibility view](../../../../src/migrations/m0386_ad_patch_unlocks.rs)
applies the unlock to queued builds, registry staging, and activation.
The [administrator reconciliation service](../../../../src/services/git_sync/patch_reconciliation/mod.rs)
previews and atomically applies ZIP-only repository settings after scoring starts.
It checks the immutable package and registered starter, retains the normal scoring
lock, and never queues builds or service replacements. Its
[PostgreSQL/API regressions](../../../../src/services/git_sync/patch_reconciliation/tests.rs)
cover stale reviews, authorization, mixed changes, and retained patch artifacts.
The [SSH bastion](../../../../src/services/ad/ssh.rs) denies new shells and revokes open
player SSH sessions for hosted challenges with ZIP patching enabled.
For SSH challenges, the [recent flag check](../../../../src/services/ad/ssh/recent_flag_gate.sql)
uses accepted captures for the connecting participation and challenge. The
[PostgreSQL regression](../../../../src/services/ad/ssh/source_session_tests.rs) covers expiry
and separation between teams and challenges.
The [SSH source registration](../../../../src/services/ad/patches/ssh_sources.rs) maps selected starter files to their running container paths before kickoff.
The [hosted SSH observer](../../../../src/services/ad/patches/ssh_observer.rs) records scoped file identities while the team shell is active. Its [Docker regression](../../../../src/services/ad/patches/ssh_observer/tests.rs) checks repeated edits, service replacement, and separation between teams.
The [SSH recovery download](../../../../src/controllers/game/ad/patch_preview/ssh_recovery.rs) reconstructs the owning team's starter ZIP with the registered files retained from a shell session.
The [starter image migration](../../../../src/migrations/m0371_ad_patch_starter_images.rs)
pairs the source with the organizer's pregame build and protects local images during cleanup.
Its [HTTP and PostgreSQL regression](../../../../src/controllers/edit/ad/patch_starter/tests.rs)
exercises replay, replacement, simultaneous registration, and game ownership.
The [per-service image history](../../../../src/migrations/m0372_ad_service_image_history.rs)
records the current and previous distinct image at endpoint publication. The
[runtime regression](../../../../src/services/ad/reset_runtime_tests.rs) checks reconciliation
across an interrupted reset and the [publication tests](../../../../src/services/ad/service_lifecycle_tests.rs)
cover retention and older servers.
The [organizer setting](../../../../web/src/components/admin/AdPatchActivitySetting.tsx)
saves the [visibility policy](../../../../src/controllers/edit/ad/patch_activity.rs).
The [ZIP default migration](../../../../src/migrations/m0399_ad_zip_activity_defaults.rs)
seeds scheduled games with hosted ZIP starters. Only administrators can enable
future counts during play. The archive remains closed for that activation.
The [activity service](../../../../src/services/ad/patches/activity.rs) applies the
completed-tick delay and division scope to [deployment receipts](../../../../src/migrations/m0398_ad_patch_team_delay.rs).
The [player route](../../../../src/controllers/game/ad/patch_preview/activity.rs)
serves the [live activity panel](../../../../web/src/components/competition/AdPatchActivity.tsx)
and the separate [closed-game archive](../../../../web/src/components/competition/AdPatchArchive.tsx).
The same panel searches released ZIPs by team and tick. The separate
[development QA uploader](../../../../web/src/components/competition/DevQaUploads.tsx)
uses the [scoped batch policy](../../../../src/services/ad/patches/playtest/batch.rs)
and [private revision storage](../../../../src/services/ad/patches/history.rs).
The [deployment control](../../../../web/src/components/competition/AdPatchBuildAction.tsx)
shows the organizer-controlled automatic ZIP sharing rule. The
[activation route](../../../../src/controllers/game/ad/patch_preview/activation.rs)
queues the exact revision. The [publication trigger](../../../../src/migrations/m0405_ad_zip_sharing.rs) checks the event policy, starter access and `ad.zip.shareDeployedZips` on new successful deployments. The [starter editor](../../../../web/src/components/admin/AdPatchStarterInput.tsx) controls per-challenge sharing independently of delayed counts. A [publication receipt](../../../../src/migrations/m0400_ad_published_zips.rs)
allows [download](../../../../src/controllers/game/ad/patch_preview/source.rs)
only after the activity service confirms eligibility before and after export.
The [HTTP regressions](../../../../src/controllers/game/ad/patch_preview/tests/activity.rs)
check finalization, practice mode, division visibility, receipt retention and pagination.
The [browser regressions](../../../../web/e2e/ad-patch-starter.spec.mjs) cover
automatic activity recovery after repeated service errors, server retry delays
and resuming tick updates without duplicate reads.
For files marked by the organizer, the [public diff](../../../../src/services/ad/patches/public_diff.rs) computes bounded line ranges when the team saves the ZIP. Source text stays in the team's private revision.

## Worker flag delivery and ownership

The [worker flag delivery receipt](../../../../src/services/worker/registry/flag_delivery.rs)
binds file readback to the request and worker session. Its
[regressions](../../../../src/services/worker/registry/flag_delivery/tests.rs)
cover partial replica failure, accepted commands, timeouts, and reconnects.
The [A&D worker flag writer](../../../../src/services/ad/engine/worker_flag.rs)
checks the official value, team assignment, generation and worker session before and after readback.
Provisioning checks the withdrawn endpoint and its retained backend identity.
The [round publisher](../../../../src/services/cron/round_finish/worker_delivery.rs)
requires a published endpoint and an open round delivery window to credit a receipt.
Its [scoring regression](../../../../src/services/cron/round_finish/worker_delivery/tests.rs)
publishes two team receipts in PostgreSQL and checks replay and stale assignments.
The [placement regression](../../../../src/services/worker/postgres/health_tests/ad_placement.rs)
reconnects a worker with and without verified flag delivery, then checks assignment retention, routing, and cleanup.
The [Linux worker player test](../../../../src/controllers/game/ad/player_worker_tests.rs) covers SSH edits, remote image activation, both rollback targets and scored round replay. [Stream admission](../../../../src/services/worker/postgres/validation.rs) checks the published team assignment before a new A&D connection opens.
The [team worker ownership check](../../../../src/services/ad/service_lifecycle/worker_owner.rs) locks the assignment while its service records an inactive backend or publishes an endpoint. It also checks the owner before reset or teardown can destroy a worker workload.
The [reset transaction](../../../../src/services/ad/engine/service_reset.rs) checks that ownership before retiring a service, recording its replacement or publishing the new endpoint.

## Private revision history and player UI

The [private revision history](../../../../src/controllers/game/ad/patch_preview/revisions.rs)
stores [content-addressed source](../../../../src/services/ad/patches/revisions.rs) for one hosted team service.
The [revision download](../../../../src/controllers/game/ad/patch_preview/source.rs) checks team access
and [reconstructs the ZIP](../../../../src/services/ad/patches/checkout.rs) from the pinned starter and verified file contents.
The [player preview panel](../../../../web/src/components/competition/AdPatchPreviewPanel.tsx) and
the [A&D Toolkit](../../../../web/src/components/AdGuideModal.tsx) share the same challenge entry point.
The [flag input](../../../../web/src/components/FlagInput.tsx) is shared by Jeopardy and the ZIP unlock.
The [flag verdict dialog](../../../../web/src/components/FlagVerdictOverlay.tsx) presents both results
with the same motion and challenge-specific copy.
The [player routes](../../../../src/controllers/game/ad/patch_preview.rs) handle the download
and comparison against the starter. The [PostgreSQL test](../../../../src/controllers/game/ad/patch_preview/tests.rs)
covers concurrent starter requests, revocation during upload, division access, and preview/save edit-policy parity.
The [export admission service](../../../../src/services/bulk_export.rs) bounds concurrent downloads and waiting starter requests.
Preview returns `patchAllowed` from the same [policy check](../../../../src/services/ad/patches/edit_policy.rs)
used by save, independent of the selected diff baseline; save rechecks the current policy.
The optional YAML `preserveExecutablePermissions` rule projects starter file modes
into that same policy. The [mode regression](../../../../src/controllers/game/ad/patch_preview/tests/executable_permissions.rs)
checks opt-in behavior, existing revisions, executable additions, and both preview baselines.
The [revision tests](../../../../src/controllers/game/ad/patch_preview/tests/history.rs)
also cover private comparison baselines and a teammate saving during an upload. The [browser test](../../../../web/e2e/ad-patch-starter.spec.mjs)
exercises the organizer and player flows, including a second tab observing service
replacements through the [challenge panel](../../../../web/src/components/AdChallengePanel.tsx).
