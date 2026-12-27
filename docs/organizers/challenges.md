# Create challenges

Choose the simplest challenge type that delivers the intended experience. Every dynamic runtime increases infrastructure and recovery work during the event.

## Challenge types

| Type | Use it when | Infrastructure |
| --- | --- | --- |
| Static attachment | Every team downloads the same files | File storage only |
| Dynamic attachment | Downloads or flags differ per team | File storage and generated data |
| Static container | Players share or directly access one service | Pre-provisioned service |
| Dynamic container | Each participant/team needs an isolated instance | Docker or Kubernetes backend |
| Attack & Defense | Every team defends a service and attacks targets | Container backend, checker, and event networking |
| King of the Hill | Teams compete for a shared controlled service | Container backend and working control checks |

## Control scoring and challenge type

As an Admin or Super Admin, open **Challenges**, select the challenge, save
any edits and choose **Scoring & type**. These actions remain available after
scoring starts. A game manager assignment alone does not grant access.

### Reset or restore scores

Keep the challenge enabled. Choose the action for this challenge only.

| Action | Effect |
| --- | --- |
| **Reset scoring** | Save the current points and hold every team's contribution at zero. Teams can keep playing. Solves, blood badges, check results and rounds remain recorded. |
| **Restore scoring** | Select the snapshot taken immediately before a previous scoring action. Its points stay fixed. Teams missing from that snapshot receive zero. |
| **Resume live scoring** | Recalculate points from all eligible evidence, including results recorded during a hold. |

Enter a reason and select **Preview changes**. Compare each team's current,
proposed and live points. Check the Overall totals and ranks before confirming.
The preview supports up to 500 teams. It expires after two minutes. If the
standings change, preview again. If a reply is lost, check **Decision history**
before retrying.

Each scoring action saves the previous result, so you can undo a restore too.
For A&D the snapshot records the service contribution. For KotH it records the
normalized hill points, which still use the hill's share of the event score.
Raw epoch history remains available. A scoreboard freeze keeps later
decisions out of the public view until the freeze ends.

For example, if a checker fails, reset the affected service's scoring while
investigating. To count all valid results after correcting the issue, choose
**Resume live scoring**. To keep the score from just before the reset, choose
**Restore scoring** and select that reset's snapshot.

### Change challenge type

1. If the change involves A&D or KotH and epoch scoring has started, open
   [a maintenance window](./live-maintenance) and wait for editing to open.
2. Disable the challenge on the challenge list. Wait for running instances,
   test containers and pending builds to finish. Disabled challenges are
   excluded from the active standings.
3. Open **Scoring & type → Change challenge type**. Select the new type,
   enter a reason and preview the change. Review the saved resources and any
   incompatible settings. Assigned per-team flags cannot become shared
   answers. Required static flag progress cannot become dynamic scoring.
4. Confirm, review the new settings and complete any required build before
   re-enabling the challenge. Close the maintenance window if you opened one.

The challenge keeps its ID and remains disabled until you enable it.
Conversion clears shared-container and self-reset options. Scores and snapshots
remain tied to their original format. The four Jeopardy types share one
scoring history. A&D and KotH have separate histories. Switching formats
does not translate past solves into captures or hill control.

Resetting a service concerns its runtime. [Importing a game
backup](./games#back-up-and-restore-competition-data) creates a separate hidden
game. Neither action restores a single challenge's points in place.

## Compare two A&D source ZIPs

In the admin challenge list, choose **Team patching** on an A&D challenge.
The editor shows where teams host the service and how they can patch it.
For a service hosted by RSCTF, choose **Starter ZIP for team patches**,
select the source archive intended for teams, and click **Save starter ZIP**.
Put the Dockerfile at the root. The editor displays the saved Git tree ID.
You can replace the starter before the game begins. RSCTF keeps one ZIP per
challenge in PostgreSQL, up to 72 MiB, shared across all teams. Saving a starter
prepares the original source for comparison and leaves running services in place.

For a trusted Repository Binding, you can generate the starter from the service
build context in the challenge manifest:

```yaml
type: AttackDefense
ad:
  allowEgress: false
  allowSelfReset: true
  zip:
    starterZipDownloadAccess: afterPatchUnlock
    patchPolicy:
      editableDirectory: contracts
      preserveExecutablePermissions: true
      protectedFiles:
        - contracts/Setup.sol
```

Choose one mode block per A&D challenge. Keep `allowEgress` and `allowSelfReset`
directly under `ad`. The checker also belongs to the challenge as a whole.
Provide its entry point in `checker/run.py`; the importer rejects concrete
container registry references in `ad.checkerImage`. For SSH, replace the ZIP block with:

```yaml
ad:
  ssh:
    serviceHostedBy: platform
    requireRecentFlagForSshAccess: true
    allowOwnFlagForSshUnlock: true
```

`serviceHostedBy` accepts `platform` (default) or `team`. Toolkit SSH
authenticates the team's registered key. With `requireRecentFlagForSshAccess: true`,
an accepted capture from another team on the same challenge unlocks SSH for
the whole team. Access lasts for the remaining lifetime of the captured flag.
Open SSH sessions recheck access periodically.

For platform-hosted SSH challenges, enable `allowOwnFlagForSshUnlock` to give
teams a way to unlock SSH even when every opponent has patched. It requires
`requireRecentFlagForSshAccess: true` and defaults to `false`. Players recover a
recent flag from their own service and submit it on the challenge card. This
proof grants no points and follows the same expiration rule. RSCTF withholds
the team's defense flag from player state even after unlock. Only flags from
rounds that start after the option is enabled qualify.

Use a trusted Repository Binding or set **Team patching → SSH access** in
the challenge editor. Apply changes before scoring starts or during an
authorized maintenance window. ZIP patching disables player SSH.

With `zip` selected, each team unlocks ZIP patching by submitting a recent
flag recovered from its own service in **Patch your service**. The unlock applies
to one challenge for the team and awards zero points. Design the running service
so teams can recover its flag through the challenge. The player panel displays
the defense flag after the unlock. SSH is disabled for this challenge.
`starterZipDownloadAccess` accepts `disabled` (default), `afterPatchUnlock`
(only after the requesting team unlocks its service), or `always` (eligible
teams can download the starter before unlock). The optional policy permits
edits under `editableDirectory` while protecting the listed starter-relative
files and all files outside that directory. Its source tree must match the
registered starter. Omitting the policy preserves any existing restrictions.

Existing manifests may keep their flat patch settings. Mixing flat patch
settings with a nested mode is rejected. In the flat format,
`allowStarterDownload` independently lets eligible teams download the original
source or a recovery ZIP with their SSH edits during the game.
`starterDownloadAfterUnlock` requires ZIP patching and a successful unlock
for the requesting team's own hosted service before serving the original ZIP.
It takes precedence over `allowStarterDownload`. By itself it grants no SSH
recovery downloads. All three flat options default to off for new repository
challenges. Selecting ZIP mode archives the committed `src/` tree, with `src/Dockerfile` at
the ZIP root. The source must fit in 64 MiB before compression. Keep
organizer-only material outside `src/` when allowing downloads.

Before kickoff, the first import that finds no registered starter registers it
and uses the existing image-pinning path. The normal binding build still builds
or pulls the original service image. If you pull a reviewed image, use the
same source and base image when preparing the starter.

A saved starter keeps its original image and team history when download access
changes. Set `starterZipDownloadAccess: disabled` to turn off downloads.
The **Team patching** editor can also set both permissions on a saved starter
and replace the archive before kickoff. The next repository sync applies any
permissions explicitly set in YAML.

![Hosted A&D challenge editor with the starter ZIP picker beside the SSH settings](/screenshots/admin-team-patching-hosted.png)

BYOC teams patch on their own host. Their editor explains where patches are
applied and whether Toolkit SSH requires additional setup.

![BYOC challenge editor showing team-hosted patching and SSH access](/screenshots/admin-team-patching-byoc.png)

For an SSH challenge, keep **Allow ZIP patches** off. To register files that
teams edit over SSH, include `.rsctf-ssh.json` at the
root of the organizer's starter ZIP before kickoff. List each source file
beside its location in the running container. For example, a Dockerfile that
copies `src/exercise.py` to `/app/exercise.py` uses this entry:

```json
[
  { "sourcePath": "src/exercise.py", "containerPath": "/app/exercise.py" }
]
```

After saving, expand **Registered SSH source files** to check the paths.
Registration is optional and accepts up to 32 regular files from the starter
ZIP. The list is pinned at kickoff. This setting records the organizer's
choice of paths. Open **SSH edit history** on the team's challenge or in the
admin A&D operations table to see which registered files changed. RSCTF samples
the service when a hosted Docker shell opens, once per minute while it is open,
and when it closes. Multiple saves between samples appear as one change.

The private history retains 128 observations per team service. Unchanged files
update the last-seen time. Each observation stores Git content hashes and
executable bits. An unreadable or oversized file (over 240 KiB) marks the
sample unavailable. Docker also reports files on a tmpfs mount as unavailable.
In **Team revision history**, open a saved ZIP revision and choose **Compare ZIP
with last SSH report**. The comparison checks file contents and executable bits
for the registered paths. “Added” means the ZIP contains a file that was missing
at the last sample. “Deleted” means the file was observed over SSH and is missing
from the ZIP. The report time shows when RSCTF last sampled those files.

To let teams recover edits after a hosted Docker container is replaced, add
`"retainContent": true` to each source entry whose contents the team may keep.
With the default setting, the history records only hashes and file modes.
The image's shell user must be able to read every selected file and run
`head`, `timeout`, and `base64`. A missing file records a deletion.
In **SSH edit history**, the team can download its eight most recent recoverable
observations during the game. Each ZIP starts from the organizer's starter and
applies the selected files and deletions. Other files come from the starter.
Review the ZIP and submit it through the regular patch workflow to deploy it.

When you save a starter before the game, the editor also records the challenge's
successful build by its immutable image reference. If you upload the ZIP first,
the editor shows **Build the challenge image** until the first successful build
before kickoff. Later image rebuilds keep the recorded original. Replacing
the starter ZIP before kickoff pairs the new source with the current build.
The editor shows when an original image is unavailable.

If self-reset is enabled, a player's **Reset** rebuilds their service from the
recorded original image. When no original was recorded, it uses the challenge's
current successful build. Reset discards edits inside the container and incurs
the usual SLA cost during the rebuild.

RSCTF's Docker cleanup keeps the recorded local image until the game ends.
All teams share that image. Saving a starter adds one database reference per
challenge. For registry images, retain the manifest and layers at the recorded
digest in your registry for the duration of the event.

During the game, an accepted teammate can open **A&D Toolkit → Patch your
service** and choose their hosted challenge. **Download starter ZIP** appears
when the organizer allows downloads. After unlocking ZIP patching, teams can
choose their edited ZIP and click
**Compare files** to see additions, modifications, and deletions. Preview reads
the submitted ZIP in memory. By default it compares against the team's latest
private revision, or the starter ZIP for a team's first save. Choose **Starter
ZIP** under **Compare with** to see all changes since the original. If a
teammate saves while a latest-revision preview is uploading, compare again
to see the new baseline before saving.

After comparing, a teammate can choose **Save private revision**. Open **Team
revision history** to see the time and Git commit ID of each saved ZIP. Select
a revision to see which files changed since the previous save. Choose **Download
revision N ZIP** to recover that version, including executable permissions. Saving
records source only. The service continues running its current version.
RSCTF shares the starter across teams and stores each additional file's
contents once per team service, even when the file is renamed. Each service
can keep up to 4096 revisions and 512 MiB of source blobs and manifests.

Before kickoff, go to **Event settings → A&D → ZIP patch activity → Edit visibility**. This setting applies only to hosted A&D challenges with ZIP patching.

- **Private** keeps each team's deployments visible only to that team.
- **Totals only** shows anonymous counts after one additional tick finishes.
- **By team** shows counts with team names. **Delay in completed ticks** defaults to 10 and accepts values from 1 to 10,000. With the default delay, a deployment in tick 10 appears after tick 20 finishes. Pauses, unfinished ticks and gaps in the schedule do not advance the delay.

Registering a hosted ZIP starter before kickoff selects **By team** with a 10-tick delay unless you already saved a choice. Choose **Save visibility** to change it before kickoff.

During an active event with sharing off, an administrator can choose **Enable team counts** and confirm. Only new deployments count. The delay is 10 completed ticks. This one-time action locks visibility for the event and leaves the post-event file archive off.

Players who unlock ZIP patching see the challenge, team name, deployment tick and number of successful ZIP deployments for other accepted teams in their division. Saved drafts, builds, failed deployments, resets and rollbacks do not count.

With **By team** and starter downloads enabled, successful ZIP deployments are shared automatically after the configured delay. The same division rules apply to downloads. The panel shows up to 20 shared copies per team and tick, newest first. Downloads close at the end of the event.

To keep a challenge's deployed ZIPs private, turn off **Share deployed ZIPs with other teams** under **Team patching** or set `ad.zip.shareDeployedZips` to `false` in the repository.

```yaml
ad:
  zip:
    starterZipDownloadAccess: afterPatchUnlock
    shareDeployedZips: false
```

The switch defaults to on. Omitting the field on later imports preserves the saved choice. An explicit manifest value applies on a full sync. While sharing is off, other teams still see delayed counts under **By team**, but cannot use even previously issued download links. Turning sharing back on restores eligible earlier links. Deployments made while sharing was off stay private. Teams keep access to their own revisions, and starter downloads follow `starterZipDownloadAccess`.

To share a file’s change history after the competition, add `"shareAfterClose": true` to its entry in the organizer’s `.rsctf-ssh.json` before kickoff. With **Totals only** or **By team** selected, accepted teams in the same division can open the archived challenge to see the deploying team, revision number, and which marked starter paths were modified or deleted. Each comparison uses the original starter. The archive opens after the game ends, all rounds are final, and practice mode is off. File contents, team-added filenames, SSH observations and BYOC reports stay private.

To show where a patch changed a particular file, set `"shareLineRangesAfterClose": true` on its starter entry. **Changed lines** shows which lines were added, removed, or replaced. For example, **Added in revision · 5–6** identifies two new lines in the deployed version. The archive shows file status alone for binary files, permission-only edits, files over 16 KiB or 256 lines, and comparisons with more than 16 separate edits. This option applies to newly saved ZIP revisions.

Before opening a hosted event, run `rsctf challenge patch-check PINNED_IMAGE`
on the build host with the same Docker socket and limits as the patch worker.
Use the full repository digest or local SHA-256 image ID. The command checks
the local starter, builds a disposable image with a single file and removes
its tag after import. It leaves team services untouched. If it reports
`BuilderUnavailable`, check the Docker daemon's resource limits, AppArmor
profile and support for nested user mappings. Test the service checker from
the engine network separately during rehearsal.

Run `rsctf challenge patch-preview current.zip candidate.zip` to review the
files added, modified, or deleted in a candidate patch. Both ZIPs need a
`Dockerfile` at the root. The command runs locally and prints JSON with the
two Git SHA-256 tree IDs and the changed paths. It reads one archive at a time
and does not run the Dockerfile. A change to the executable bit is a modification.
Identical tree IDs mean the two archives supply identical source inputs. When
reusing a built image, also check the base image digest and external dependencies.

To prepare a saved revision for an isolated builder, download its ZIP and use
the full `treeId` from that revision in the team's patch history API. Run
`rsctf challenge patch-context revision.zip "$tree_id" > context.tar`.
Use the tar only if the command succeeds. It contains the reviewed files and
their executable bits. A damaged ZIP or a different revision fails before any
source is written. The command only prepares the input for a build.

### Build a ZIP revision

Saving a valid private revision automatically queues a build in RSCTF. Players
see preparation, compilation, verification, and a safe failure reason in their
revision history. They can retry a failed attempt or deploy a verified candidate.
Building never changes the running service. The team chooses when to deploy.

The normal Docker installation runs one build at a time across cooperating
RSCTF replicas. Each build uses a disposable rootless BuildKit container: two
CPUs, 512 processes, and a five-minute deadline. Base and output archives are
limited to 2 GiB each; expanded layers are limited to 4 GiB. RSCTF calculates
the private build tmpfs and memory budgets from the verified base size, with
ceilings of 8 GiB storage and 10 GiB memory and no additional swap. A build
that cannot fit is rejected before starting its container. Installation-specific
budgets use `RSCTF_AD_PATCH_BUILD_LIMITS`; see the [configuration reference](../reference/configuration).
Source context limits still apply. Container state is removed
after completion or failure; a container watchdog terminates an abandoned build,
and the coordinator removes abandoned containers and unused attempt image tags.

The Docker host must enforce memory, CPU and PID cgroups and support nested
unprivileged user namespaces. The default OverlayFS snapshotter shares unchanged
image layers within the private tmpfs. If a build cannot remove inherited files
under rootless OverlayFS, set `"snapshotter":"native"` in `RSCTF_AD_PATCH_BUILD_LIMITS`
on the build host. Rehearse the full recipe to confirm the private volume can
hold the extra snapshot copies.
The pinned builder image supplies its own narrow
UID/GID mapping and mapping helpers. On AppArmor hosts, the installer loads
`deploy/apparmor/rsctf-patch-builder` using AppArmor 4. It does not disable global
policy. Missing prerequisites produce `BuilderUnavailable`; RSCTF does not
switch to a rootful build. Rootless containers share the host kernel, so keep
the kernel, Docker, and the pinned BuildKit image reviewed and patched.

The build container receives no database credentials, production Docker socket,
host directory mounts, or network access. The trusted Rust coordinator has
database and Docker access, imports the verified image, and binds it to the
Docker daemon identity. Native activation requires that same local Docker
runtime. Other runtimes need a separately verified registry receipt.

Register the starter and approved local image before kickoff. The image must
already contain the compiler and dependencies needed for an offline rebuild.
RSCTF selects the Dockerfile from the organizer's immutable starter, never from
the team's ZIP. To provide a distinct offline recipe, set `ad.zip.buildDockerfile`:

```yaml
ad:
  zip:
    starterZipDownloadAccess: afterPatchUnlock
    buildDockerfile: |
      FROM rsctf-starter
      WORKDIR /app
      COPY contracts/ ./contracts/
      RUN forge build --offline
    patchPolicy:
      editableDirectory: contracts
      preserveExecutablePermissions: true
      protectedFiles:
        - contracts/Setup.sol
```

This example assumes the approved image contains Foundry, its cached dependencies,
and the rest of the application under `/app`. Adapt the recipe to your image.
Allowed `FROM` inputs are `rsctf-starter` (the pinned approved image),
`scratch`, and previous recipe stages. External Dockerfile frontends and
variable-selected base images are rejected. Remote package downloads and image
pulls are unavailable during compilation.

The edit policy checks content and executable modes at save, build, publication,
and activation. Paths are relative to the ZIP root; files outside the editable
directory and the explicitly protected files must stay unchanged. A newer saved
revision supersedes older queued work. A completed build cannot overwrite a
newer candidate or publish after the service loses its unlock or eligibility.

Set `ad.zip.patchPolicy.preserveExecutablePermissions: true` to also preserve the
executable status of every existing starter file inside the editable directory.
New files must be non-executable. Existing executable files may keep their
executable status while their contents are edited. The restriction compares
against the registered starter, including when previewing against the latest
revision. Omitting the setting or setting it to `false` permits executable-bit
changes to editable files. ZIP permissions are normalized to executable or
non-executable; other Unix permission bits are not retained.

Administrators can reconcile ZIP patch settings for an existing hosted ZIP
challenge after scoring starts. This operation requires the retained repository
package and an exact match between repository `src/` and the registered starter,
including executable permissions. Only `ad.zip` patch policy, build recipe, and
starter download access may change. Other package changes, including runtime,
scoring, and checker changes, require a normal maintenance window. Repository
scans can update challenge text, hints and attachments while scoring continues.
The recipe must pass the offline approved-base validation. Omitted policy or
recipe fields retain the existing setting; download access defaults to disabled.

Use an authenticated administrator session to call:

```text
POST /api/admin/repobindings/{bindingId}/challenges/{challengeId}/patch-settings/preview
```

Review `current`, `proposed`, `sourceCommit`, and
`starterTree`. Apply exactly that preview with:

```text
POST /api/admin/repobindings/{bindingId}/challenges/{challengeId}/patch-settings/apply
Content-Type: application/json

{"sourceCommit":"<reviewed commit SHA>","expectedRevision":"<preview expectedRevision>"}
```

A stale preview returns HTTP 409; preview again before applying. Publication
rechecks administrator access and configuration, updates the patch settings
atomically, and records an audit entry. It does not build, restart, or replace
services, change unlocks, or remove saved revisions and candidates. Existing
revisions must satisfy the current policy before building or activating.
Patch reconciliation applies only the reviewed patch settings. Check the
[repository scan result](./sample-repository#understand-rescans) separately
for other changes in the same commit.

One successful private candidate per service is stored in PostgreSQL in chunks
of up to 1 MiB. Allow up to 2 GiB per candidate plus source history, WAL, and
transaction overhead. A failed build preserves the previous candidate.
When a hosted service publishes an endpoint, RSCTF records the immutable image
used to launch it. Local Docker cleanup retains that image and the team's last
distinct published image until the game ends. Restarting on the same image
preserves the previous version. An interrupted reset keeps its staged image
even if the organizer rebuilds the challenge during recovery. When a hosted
container stops, automatic repair uses the team's last published image and its
current round flag. Before removing a stopped Docker container or resuming an
interrupted reset that still has its old container, RSCTF checks that Docker
can load the selected image. If staging fails or a stored flag prevents the
repair, the old container and its files stay on the host. On resuming a
reset, RSCTF also checks the prepared round
and its official flag before removing the old container. If the round has
ended or its flag is missing, the surviving container keeps its files.
If the saved challenge settings exceed the deployment's current resource
limits, reset and rollback keep the live service online. Adjust the settings
and retry. On Kubernetes, a missing or invalid Kata RuntimeClass also stops
replacement before RSCTF removes the existing Pod.
A stopped service's address is withdrawn so it cannot route
players to a different workload.

Hosted A&D services receive `RSCTF_FLAG_FILE=/flag`. Start without a flag,
allow the runtime to write the file and read it again on each request.
The file may be empty or absent until the first delivery. Keep `RSCTF_FLAG`
out of service images and launch scripts. RSCTF rejects images that declare
that variable. The separate A&D checker still receives it.

RSCTF checks the runtime environment again on creation and retry. The
service must have exactly one configured flag path. On Kubernetes, use
an explicit path on the challenge container and avoid `envFrom` there.
RSCTF cannot verify the contents of those sources. For existing deployments
follow the [file-only upgrade steps](../deploy/operations.md#upgrade-hosted-flag-delivery).

During a round, RSCTF writes the current flag to the replacement's file and
reads it back before publishing the endpoint. Automatic repair uses the same
check. Existing scoring receipts keep their original backend identity.
RSCTF records the container ID on the reset job and the service in one
transaction. If that worker stops, its successor can publish the same container
with its files intact. If the round changes during launch, RSCTF verifies
the current flag on that same replacement before publishing its address.
Existing services begin recording history at
their next publication. Keep portable digests available in your own registry.

If an organizer resets a service while its check is pending, A&D Ops shows
**SLA exempt**. That check counts neither for nor against the team. If the
next round opens while the same restart still holds the service offline,
its pending check is also exempt. After service returns, the next
check uses the last completed verdict to calculate recovery credit. A reset
leaves completed checks intact. Player resets still count as downtime when
they interrupt a check.

In **A&D Ops**, open **Service history** in a team’s challenge cell to
compare verdicts with the timing of ZIP deployments, rollbacks and resets.
The view shows 20 rounds per page and up to five recent operations per
round. An operation spanning two rounds appears in both. Times refer to the
request and completion of each job. **SLA exempt** identifies excluded checks.
History uses the retained job records and omits private runtime and checker
output. Select **Refresh** for the latest results.

### Review a single SLA exemption

An event manager or platform administrator can open **Review round SLA**
on a completed, unsuccessful check in **Service history**. Confirm the
platform incident independently, then choose the platform, checker or
delivery fault. Healthy checks, pending rounds, automatic exemptions and
recorded player replacements are ineligible.

Choose **Preview change** to see the original verdict and whether this
team's check will count. Confirm **Exclude from SLA** within two minutes.
To undo the decision, review the exemption and preview **Count in SLA**.
Refresh history if the response is lost. A new preview replaces your
previous one for the event. A change to the evidence, another decision or
loss of organizer access invalidates the confirmation.

Both actions record the organizer, reason, time and original check and
delivery evidence. The scorer recalculates SLA and recovery credit from the
affected epoch onward. Raw verdicts, captures and flag qualification stay
unchanged. Reverse the exemption before making a separate verdict correction.

Open **A&D Ops → Reset jobs** to check a reset before trying again.
Queued and running requests appear first. Search the current page by team,
challenge or job ID. Use **Older** for earlier requests. Each completed job
shows its outcome and finish time. A successful reset confirms the replacement
finished. Check **Team status** on the next scoring round to verify service health.

Hosted A&D ZIP-patch services are **stateless**. Keep mutable state in
bounded memory or recreate it during startup. Check every base image as
well as the final stage. Even an inherited Dockerfile VOLUME declaration
makes an image ineligible. Do not rely on a writable layer surviving a
reset, patch, rollback, repair, or move to another host.

RSCTF validates the approved starter and patch output and rechecks the
chosen image before replacement. If it encounters a persistent or unknown
mount, replacement stops. An administrator must preserve the existing data
and recreate the service from a stateless starter. Follow the
[mandatory upgrade inventory](../deploy/operations.md#stateless-hosted-ad-cutover).

For a hosted challenge with player resets enabled, **Restore previous image**
selects the last different image that actually served that team. The platform
pins the selection in its rollback job and verifies the current service before
retiring it. Each team's service can run one replacement at a time.
A successful ZIP deployment starts a 30-second wait before the next ZIP
deployment. Starter resets have their own cooldown, five minutes by default
with a 30-second minimum. Rollback is available as soon as the active
operation finishes and leaves both timers unchanged.

### Optional registry export

Native local Docker builds are already staged for player deployment. The
following tools are for installations that additionally distribute verified
images through a private registry. They are not required by the native builder.

On a trusted administration host, install the transfer tools:

```sh
python3 -m venv patch-worker
patch-worker/bin/pip install -r scripts/ad-patch-builder/requirements.txt
```

An organizer can export a ready build to a new
private file. Use the team's service ID, revision number, and attempt UUID
from its build status. The export checks the archive size and SHA-256 digest
and stops if a newer build replaces the selected one during transfer.

```sh
patch-worker/bin/python scripts/ad-patch-builder/export.py \
  --service "$service_id" --revision "$revision" --attempt "$attempt" --output candidate.oci.tar
```

The command prints the archive digest. Add `--json` to print the archive
digest, the OCI manifest digest for a registry, and the Docker image config
digest together. These identify the exact build attempt that was exported.
Exporting leaves the team's running service on its current revision.

To distribute candidates through a registry automatically, install `skopeo`
on a trusted host, give its account push access to a private event namespace,
and grant the runtime pull access. Set `RSCTF_DATABASE_URL` on that host.
Run one registry watcher per hosted challenge:

```sh
patch-worker/bin/python scripts/ad-patch-builder/stage.py \
  --watch-challenge "$challenge_id" \
  --repository registry.example.org/private-event --authfile "$registry_authfile"
```

The watcher checks for eligible builds on startup and waits 30 seconds between
passes. For local Docker, enter the registry's host (including its port) and
read-only account in **Administration → Settings → Pull credentials**. The host
must match the registry in the image digest. Docker also needs to trust its TLS
certificate. The watcher transfers one team's latest ready candidate at a time. A failed
transfer is retried on a later pass while other teams can continue. On restart
it skips builds with a recorded registry digest. Configure a process supervisor
to restart it if the database connection drops. The team chooses when to deploy.

To transfer a single build manually, specify its service, revision and attempt:

```sh
patch-worker/bin/python scripts/ad-patch-builder/stage.py \
  --service "$service_id" --revision "$revision" --attempt "$attempt" \
  --repository registry.example.org/private-event --authfile "$registry_authfile"
```

For a private CA, add `--cert-dir "$registry_cert_dir"`. The command verifies
TLS and the manifest and config digests, then records the immutable reference
under `private-event/service-<id>`. Retrying the same transfer is safe.
Staging leaves the active service running. On Docker with player resets enabled, the
owning team can open **Team revision history**, select the build and choose
**Deploy revision** after its cooldown. The service must already have a
recorded running image and a registered starter image. Before replacing it,
RSCTF rechecks the selected build attempt and its registry digest.
Docker and Kubernetes use ordinary replacement workloads. Give the
challenge namespace pull access to the registry holding the staged image
and keep each immutable digest available for inspection on the build daemon.
A Kubernetes replacement may have a different endpoint. Refresh the target list.

#### Reclaim space in a dedicated patch registry

Patch images are pushed by digest. A registry policy that deletes untagged
manifests can remove a team's active or rollback image. For a self-hosted Docker
Distribution registry dedicated to a single RSCTF patch namespace, use the
following sequence in your registry maintenance job.

Add `--retain-images` to your `stage.py --watch-challenge` or single-build
command to update retention tags as new builds arrive. The watcher verifies
the required tags before publishing each build to players. If tagging fails,
the watcher retries on its next pass. The namespace-wide maintenance pass
also covers builds staged before this option was enabled.

1. Pause staging and changes to hosted services, challenges and patch jobs.
   Keep writers paused until collection finishes. The registry must still accept
   tag writes during the next step.
2. Run the command below against the platform database and require a successful
   exit. Its account needs pull and push access. The host's skopeo policy must
   allow the dedicated patch namespace as a source.
3. Stop the registry or switch all registry replicas to read-only mode. Run
   Distribution's `registry garbage-collect --delete-untagged <registry-config>`
   against that registry's storage. Restore write access and resume RSCTF
   writers after it finishes. Distribution collects across its entire store;
   use this sequence only for a store dedicated to these patch images.

```sh
patch-worker/bin/python scripts/ad-patch-builder/retain.py \
  --repository registry.example.org/private-event --authfile "$registry_authfile"
```

The command reuses `rsctf-retain-*` tags for the current candidate, active
and previous images, organizer images, and images needed by pending or running
patch, reset and rollback jobs. It verifies each manifest by digest and reads
the database references again before reporting success. Reserve those tags for
RSCTF. A repository with live references keeps numbered slots up to its
historical peak of simultaneously referenced manifests, plus one bootstrap tag.
In repositories
whose last database reference has been removed, old retention tags remain until
the organizer retires the event registry. Docker-local image IDs use the
platform's local image retention. Apply `--cert-dir` when using a private CA.

To rehearse with five hosted services, generate a separate hidden event from
the bundled example repository. Each service includes a starter ZIP, two
working patch revisions, a ZIP that fails to build, and a checker. Record the
value of `GET /installation` for each team's service before the first patch.
After activation or rollback, verify that the replaced service has a new
process identity while the peer and any failed-build target stay unchanged.

```sh
git submodule update --init examples/challenge-repository
python3 examples/challenge-repository/tools/ad-patch-rehearsal/generate.py ../rsctf-rehearsal
```

## BYOC source history

The team runs the setup command shown on its challenge page. For example,
`sh setup-13-50.sh` starts the service and reporting agent for game 13,
challenge 50. Teams using **Bring your own service** save `compose.yaml` in a
folder for that challenge and run `docker compose up -d` there. Both methods
start source history in the background.
The setup script requests the reviewed image revision selected at download
time. If that revision becomes unavailable, a reinstall keeps the team's
existing service and configuration. A fresh script can install a newly
reviewed revision when the Compose file still matches the generated settings.
If a team customizes the generated service definition, setup preserves that
file and leaves the team in control of the running or stopped service.
Teams already running the standalone Compose download
continue managing that stack from their original challenge folder.

- For a fresh installation with a reviewed image whose Dockerfile uses
  `WORKDIR /app`, `/srv/app`, `/opt/app`, `/usr/src/app`, `/var/www/html` or
  `/rsctf-source`, setup shares that directory with the agent read-only.
  Docker seeds a volume from the image once per image revision. Edits inside
  the running service persist across container recreation with the same volume.
  The agent needs read access to registered source files. The BYOC example
  installs its application with `COPY --chown=nobody:nogroup --chmod=0644`
  so a private build checkout also works.
  Allow disk space for one copy of that directory per installed revision.
- The standalone Compose file, placeholder, other image layouts, and existing
  services upgraded from a bundle without a source volume use `./service-src`
  next to the Compose file. Put the service's build context there to observe
  host-side patches. Edits elsewhere in those containers are outside coverage.

The agent checks common source files and build manifests once per minute.
It skips hidden paths, dependency directories such as `node_modules` and
`vendor`, and files or directories mounted separately inside the source tree.
To select exact paths, put a `.rsctf-files` list in the watched directory,
one relative path per line. If that list includes a path on another mount,
the agent reports that the source could not be read. An empty list disables observation.
Existing bundles with an explicit list retain that behavior.
The server collects up to four reports at a time. Connected agents waiting
for a slot are served in order.

Only paths, Git SHA-256 blob IDs and executable permissions are reported.
Contents stay with the team. The agent reuses hashes for unchanged files.
Each scan supports 128 files, 8 MiB per file and 64 MiB total. Discovery visits
up to 2,048 entries and 16 levels of directories. If a limit is exceeded, the
agent reports that the source could not be read. A change reverted between
samples can go unseen.

Teams can open **Source history** on their BYOC challenge during the game.
Platform admins can open it on the team's service in **A&D Operations**.
RSCTF retains the last 128 distinct reports per service and displays the time
of the latest report. Existing v2 agents continue serving traffic and flags and
show a legacy-agent status. The team controls its deployed image and rollbacks.

## Required content

Write the description for someone who has not seen the challenge source. State:

- The goal and flag format
- What files or endpoint are provided
- Whether destructive actions are expected
- Network scope and prohibited targets
- Any unusual client/tool requirement
- What evidence to send privately if the challenge fails

Do not put deployment secrets, checker credentials, or real flags in the player-visible description.

## Flags and scoring

Add at least one valid flag or configure the dynamic flag behavior required by the challenge. Test exact casing and whitespace.

Choose an initial score, minimum score, and decay method. rsctf supports standard exponential, linear, and logarithmic decay, plus first/second/third-solve bonuses. Simulate expected solve counts so the final value is not surprising.

For repository-managed Jeopardy challenges, select the curve in `challenge.yml`
or `challenge.yaml`:

```yaml
name: Example challenge
type: StaticAttachment
# Uncomment to select Standard, Linear, or Logarithmic explicitly.
# scoreCurve: Standard
minScoreRate: 0.01
difficulty: 5
```

`scoreCurve` accepts exactly `Standard`, `Linear`, or `Logarithmic`. The capitalized
key spelling `ScoreCurve` is also accepted; exports use `scoreCurve`. Invalid
values fail validation instead of being ignored. If the field is omitted or
null, new challenges use `Standard` and existing challenges keep their saved
curve, including selections made in the admin editor. Push-on-edit always
exports the selected curve, including `Standard`.

Set the curve before the event starts. Repository sync preserves locked
Jeopardy scoring once the event starts or the challenge has submission/solve
history; a requested curve change is reported as a deferred grading update.
The curve does not replace A&D or KotH scoring rules.

## Multiple flags on static Jeopardy challenges

For `StaticAttachment` and `StaticContainer`, select **Flag completion** in the
challenge editor or set `flagSolveMode` in the manifest:

```yaml
name: Two phases
type: StaticAttachment
flagSolveMode: Required
flags:
  - "example{phase_one}"
  - "example{phase_two}"
```

`Any` is the default: any listed answer earns one full solve and the current
challenge value. Further answers earn no additional points.

`Required` awards progress for each distinct listed answer. With two answers,
one earns half the current value. With three, one earns a third and two earn
two thirds. Duplicate configured values represent one answer, and repeated
submissions never add progress. Full-solve recognition and first blood require
all answers. This setting is unavailable for per-team variants, A&D and KotH.

Dynamic scoring uses the sum of eligible progress fractions. Teams at `1/2`,
`2/2`, and `1/2` contribute `2.0` effective solves. Each team's base contribution
is recalculated as `floor(current challenge value × completed / required)`.
Rounding applies to total progress, so a 1,000-point three-flag challenge awards
333, 666, then 1,000 base points. Full solves retain the event's configured blood
bonus and its existing rounding rule. Deadline, division and freeze rules apply
to each flag's submission time.

Choose the mode before competition scoring locks. Repository sync preserves
locked grading settings; omitting the field preserves an existing selection.

## Attachments

Upload only the files players need. Remove credentials, source-control history, internal hostnames, and unintended answers. Download the attachment using a normal player account before enabling the challenge.

Local challenge attachments may be up to 192 MiB per upload request. The player download is content-addressed and streamed, and supports a single HTTP byte range so interrupted downloads can resume without loading the complete file into an rsctf replica's memory.

## Container challenges

Configure the image, exposed port, memory, CPU, and lifetime. Then:

1. Build or pull the configured image and confirm rsctf reports success; rsctf
   records the resolved immutable digest used at runtime.
2. Launch a test instance through rsctf.
3. Connect through the player-visible endpoint.
4. Verify flag delivery and restart behavior.
5. Destroy the instance and confirm cleanup.

Prefer a repository digest in the challenge definition. A mutable tag may be
used as build input on a Docker-backed installation, but rsctf resolves and
provisions its immutable digest. Changing the tag clears that pin and requires a
new successful build/pull.

For a Docker build from a source ZIP, RSCTF applies the configured tag after
BuildKit finishes and RSCTF verifies the resulting image ID. If the build fails
or the build response is interrupted, the previous tag stays available. You can
retry the build while existing instances continue serving their current image.

Ordinary Docker instances use a writable container layer. This also applies
to Jeopardy services on isolated proxy links. Replacing an instance discards
that layer, so recreate any required runtime files at startup.

Docker starts the entrypoint as the image's configured `USER`. Give the
service account write access only where needed. If setup requires root,
switch to the service account before accepting player connections.
Dockerfile labels do not select a filesystem or privilege policy.

::: warning Kubernetes limitations
Regular Kubernetes challenges use NodePort services. Private registry credentials are not currently injected into generated challenge Pods. Bring Your Own Container (BYOC) and several build, terminal, and snapshot paths remain Docker-only or incomplete. Test your exact mode in the target cluster.
:::

The default Docker deployment supports **Open** networking with
**PlatformProxy** for player-facing challenges. **Isolated** networking
normally supports exec-only workloads. On deployments with
[isolated proxy links](../deploy/scaling.md#isolated-docker-proxy-links),
Jeopardy services can also use **Isolated** with **PlatformProxy** and a
volume-free image. Confirm capacity with the administrator before selecting
this mode. Isolated services have no outbound access or published Docker
host port. Include startup dependencies in the image and verify that a
fresh instance works through the player-facing proxy.

## A&D challenge checks

In addition to the container test, verify:

- Each focused check is deterministic, read-only, and order-independent; the
  whole shuffled suite completes well inside one tick.
- Flag planting and retrieval work after a service restart.
- `allowEgress` matches the deployment backend: keep it `false` for Docker,
  which fails closed, or use Kubernetes when the service genuinely needs
  per-workload isolated outbound access.
- Self-reset and SSH behavior match the published rules.
- Two teams can reach each other only through the intended path.
- A failed service produces the expected availability result.
- The registered A&D check suite collectively verifies complete service health
  and the current flag. Every function is attempted once in shuffled order.
- A failed function does not skip the remaining suite; verify aggregate verdict
  priority is InternalError, Offline, Mumble, then OK.

Shuffling checker request order or varying fingerprints is useful
defense-in-depth against brittle checker detection, but it does not hide a
stable checker source IP. Do not treat the shuffled suite as a complete
Superman-defense mitigation or claim that it prevents source-IP allowlisting.
Pair it with clear event rules, network design, monitoring, and player-visible
functional checks. The legacy `@ad_checker` / `@koth_checker` single-function
API remains valid when variation is unnecessary.

## KotH format

After warmup, official scoring starts when at least one enabled hill has a
successful image build, a provisioned target, and a prepared checker, and the
event's roster and lifecycle requirements are satisfied. RSCTF freezes that ready
hill set. A broken hill no longer holds back the other hills; the operations page
lists excluded hill IDs and their missing prerequisites. Repairing an excluded
hill does not add it to an already-started competition. Prepare every intended
hill before the first scoring boundary if they must all count.

Choose one format before official scoring; RSCTF freezes it with the hill:

- **Container marker** is exclusive boot2root KotH. RSCTF reads
  `/koth/king`, qualifies one holder, and scores acquisition, control, and
  reliability.
- **Leaderboard KotH** is multi-team application or protocol KotH. Every
  eligible team can score in each challenge-native finalized wave. The
  platform-managed target reports completed activity, ordered objective evidence,
  and a Crown only for one unique leader; RSCTF normalizes it and applies the
  constant 95% relative-performance plus 5% Crown formula. An exact top tie has
  no Crown.

Leaderboard mode is not merely another marker transport. It has no single holder,
provisional crown, or champion-cooldown score. It still uses pristine lifecycle
resets, exact capability generations, an independent functional checker, and
field-wide voids for platform failures.

Configure Leaderboard reporting from the KotH operations table before official scoring.
Set the private managed-reporter origin on the lifecycle-owning rsctf role. See
[Managed Leaderboard KotH reporting](./koth-api-observer) for evidence design,
normalization, anti-cheat rules, the wire contract, and the runnable example.

## Review and enable

Keep new challenges disabled until another organizer reviews the description, downloadable files, flag, scoring, and runtime. Enable them only after testing with a non-admin account.

## Import from GitHub

Repository bindings can import events and challenges from Git. A bound repository needs a `.gzevent`; standalone `challenge.yaml` files are not imported. A rescan preserves operator-edited game settings and updates challenges in place by binding-relative manifest path, retaining challenge IDs and solve/scoring history. Missing played manifests are retained as disabled tombstones or rejected while event state still depends on them; they are never silently cascade-deleted.

Hints saved in the challenge editor or imported from `challenge.yaml` are private drafts. Use **Release hint** in the challenge editor to publish them to players in order. Use **Unrelease hint** on the latest released hint to return it to draft; repeat from the end to retract more than one. Appending a draft preserves the released prefix, while editing or reordering a released hint retracts that hint and every later hint until an organizer releases them again. Hints on already-enabled challenges remain released when upgrading from a version without explicit hint publication; hints on staged, disabled challenges remain drafts.

The [live sync policy](../deploy/github#repository-sync-during-live-play)
requires repository sync to remain unrestricted when a challenge starts.
Use **Scan** for an immediate update or configure scheduled scans. Check
the [scan result](./sample-repository#understand-rescans) for deferred changes.

Private repositories use a PAT stored in PostgreSQL, so database backups are sensitive. Push-on-edit needs a writable branch and write-capable token.

A checker may put `requirements.txt` beside `run.py` or at `checker/requirements.txt`
when the entry point is `checker/src/run.py`. Every entry must be a simple,
exact PyPI pin. RSCTF installs accepted packages wheel-only and
rejects URLs, local paths, pip options, editable installs, version ranges, and
source builds. Review the repository commit and dependency pins before scanning:
checker preparation is a trusted administrator action and needs outbound PyPI
access from the RSCTF process performing it. Before publication, the new virtual
environment is checked for its pinned distributions, valid entry point syntax,
and the top-level modules named by startup imports. Python resolves dynamic
submodules and import hooks during sandboxed execution. Preflight failures
appear as preparation errors.

If an existing checker environment is incomplete, use **Scan now** on the
trusted repository binding to prepare a new revision from the same checker
source. Once A&D or KotH has started scoring, run the scan during a live
maintenance editing window and apply the window when preparation succeeds.

See [GitHub integration](../deploy/github#challenge-repository-bindings) for the operational model.

For a complete working layout, import the [sample challenge repository](./sample-repository), which contains all six challenge types and explains the current Dynamic Attachment/Kubernetes limitations.
