# Error inbox

Platform administrators open **Administration → Errors** at `/admin/errors`.
Issues group application failures by source, code, route template and static
location. A new occurrence reopens a resolved issue as recurring; ignored issues
stay ignored. Details show occurrences, hourly retained counts, releases,
request/operation/job references, and participant feedback.

## Investigate one occurrence

Paste the full `ERR-…` reference into **Find an issue**, then open **View issue**.
The matching occurrence and its feedback are selected across all retained
records. Without a reference, browse the 50 most recent occurrences, newest
first. The hourly counts and **Issue status** apply to the entire group.

**Copy trace** copies diagnostic fields from the selected occurrence. It omits
participant text, contact information, routes, source paths and component names. Keep traces
within the team responsible for the service.

| Source | Useful details |
| --- | --- |
| API | Matched route template, method, HTTP status, time to response headers and a numeric retry delay when available |
| Control job | Job kind, execution time, failure category and originating request and operation IDs |
| ZIP build | Failed attempt, service ID, revision, execution time and build failure code |
| Browser | Document build, resource category, up to eight compiled positions and the matching UI source locations when available |

The timestamp uses UTC. Durations exclude queue time. A suggested next check
is a diagnostic lead. Some failures have only a general category. Missing
fields mean the occurrence did not record that information.

### Browser source locations

In **View issue**, select the occurrence and look for **UI source location**.
The first matching application frame shows the repository file and one-based
line and column. A named JSX component appears when the position is inside its
definition. If a utility failed, the next matching component has its own frame
number and position. Expand **Browser stack** to inspect the original frame
order. Check the code at the displayed build commit. A frame identifies a
location in the reported stack and cannot prove root cause on its own.

The release build converts hidden source maps into a private index and excludes
the maps and index from the public frontend. The Docker image places
`/app/web/.rsctf-ui-traces.json` beside the static directory. For a custom
build, supply the same full Git commit to `VITE_APP_GIT_SHA` and
`RSCTF_GIT_SHA`, set `VITE_APP_GIT_NAME` to the server package version,
and keep `web/.rsctf-ui-traces.json` in the parent of `RSCTF_STATIC_DIR`.
Never serve the parent directory. The inbox writer loads this file once at
startup. Only matches from the same release, commit and bundle are saved with
the occurrence. Those matches remain available after a rollout.

Older reports, stale tabs, missing indexes, browser extensions, vendor code
and failures with no usable JavaScript position may have only numeric frames
or no location. A failed resource download can occur before any code executes.

### Server source locations

For an internal error with a **Source ID** and a build commit, run the command
shown in the trace from a local RSCTF checkout containing that commit.

```sh
python3 scripts/resolve-error-site.py <full-commit> <source-id>
```

The command reads the Git tree at the reported commit without changing your
checkout. It matches the opaque source ID to a tracked Rust file and prints
the line and column when available. The position identifies where RSCTF
constructed or recorded the error. Inspect the surrounding code and correlate
the reference with operational logs. A dependency outside the repository may
have no match.

## Automatic reporting

Every HTTP response carries a server-generated `x-rsctf-request-id` beginning
with `ERR-`. Internal JSON errors also include `reference`. Supplied request IDs
are replaced. Share the reference with administrators instead of copying error
diagnostics. Control jobs and ZIP builds retain the originating request UUID.
For API `5xx`, `x-rsctf-error-reported: 1` means the diagnostic queue accepted
the occurrence. The request reference alone does not prove that it was queued.

Capture covers API `5xx`, browser network/gateway failures, React boundaries,
uncaught script errors and promise rejections, application error tracing,
repository scan failures, expired worker sessions, control-job failures/timeouts,
ZIP build failures, and checker infrastructure failures. Ordinary client errors,
canceled requests, wrong answers and participant-attributed checker results do
not create automatic incidents. `4xx` increments `rsctf_http_client_errors_total`.

When a player tries to start an instance without a usable immutable build or
pull, the API returns `503` with `ChallengeAssetUnavailable`. Open the linked
challenge and check **Administration → Builds**. The client stops automatic
retries for this error.

## Browser failures around a rollout

Use the issue code and resource fields to choose the next check.

| Code | What to check |
| --- | --- |
| `RuntimeScriptFailure` | Uncaught script execution, including an extension origin when known |
| `DynamicChunkFailure` | Failed import or Vite preload, including [retained chunks](scaling.md#keeping-browser-tabs-working-during-updates) |
| `AssetLoadFailure` | Script, stylesheet, image, font or other resource delivery |
| `UnhandledRejection` | Unhandled promise rejection without a recognized import failure |

Older clients may still report `ScriptFailure`. Browser reports carry a route
category, a validated build identifier, bounded coordinates when available,
and optional resource kind and origin/hash indicators. Resource addresses,
queries, exception text and stack strings stay out of reports. Repeated signals
for the same failed resource are coalesced. The client leaves unsaved work in
place and never forces a page reload.

`documentRelease` compares the document build with the receiving replica.
`documentBeforeRelease` estimates whether the tab predates the last responding
web replica's asset publication using its reported age. A missing observation
leaves it unknown. During a mixed rollout different replicas can give different
answers. Review deployment timing alongside the build IDs.

Only the readiness rejection explicitly marked as graceful draining is excluded
from automatic HTTP capture. Unexpected readiness failures still produce issues.

## Competition configuration

**Docker blocks allowEgress=true for A&D and KotH** identifies the game
and challenge. Check **Readiness** for all affected challenges. Docker requires
`ad.allowEgress: false`. **Challenge runtime profile unavailable** means the
selected profile could not be resolved on the responsible deployment.
Use the approved maintenance workflow for runtime edits once scoring starts.

RSCTF skips incompatible launches and records at most one occurrence per
configuration reason, game and challenge in 15 minutes across replicas.
The cooldown applies only to reporting. A corrected challenge can qualify at
the next applicable reconciliation. Existing scoring boundaries still apply.

## Player challenge reports

Accepted participants can select **Report challenge** below the description
of a visible challenge during the event or in practice. No solve is required.
The player describes what went wrong and can add an expected result and allow
contact. **Send report** shows an `ERR-` reference after the report is saved.
Retrying the same draft in the same session reuses the reference.

Open **Player challenge report** in **Administration → Errors**. Reports are
grouped by game and challenge. Each description appears under **Participant
feedback** with its own reference. For a failure that already has an automatic
reference, choose **Add more details** to keep the feedback on that issue.

## Privacy and feedback

Automatic events contain fixed categories, code-authored route templates and
locations, typed identifiers, release metadata, and coarse browser/OS families.
Browser frames send bounded line and column numbers and, for recognized same-origin
bundles, a 128-bit hash of the public asset path. Messages, function names,
filenames, URLs and raw stacks are discarded before transmission. The server
rejects source fields in reports and discards the lookup hash after use. Only
the private build index supplies repository paths and component names to the
administrator detail view. The index contains no source text. Treat browser
positions and build metadata as unverified diagnostic hints.

Automatic reports exclude bodies, flags, submissions, cookies, tokens, VPN/SSH
configuration, attachment or patch content, raw IPs, console output, DOM,
screenshots, replay and browser fingerprints. Affected-session counts use a keyed
digest of a random, memory-only ID, reset on reload/authentication changes. They
are not unique-account counts. Session digests are never returned by admin APIs.
Originating request IDs and session digests on durable jobs/builds follow those
records' existing retention; they do not retain browser or account details.

When reporting is accepted, the client shows “This error was automatically reported”
with its reference. If reporting fails, it offers up to two manual retries.
**Add more details** opens optional feedback only for an existing report; opening
or submitting it does not send the automatic event again. Sending requires the
matching diagnostic session; a reference alone does not authorize reading or feedback.
Descriptions are visible only to platform administrators. Account identity is
attached only when signed in and with permission to contact. The form warns against
private content and the server removes recognizable URL, credential and
flag-shaped tokens. Arbitrary challenge answers cannot always be recognized in
voluntary free text.

## Bounds and availability

Each process has a 256-event queue, a 600-event/minute limit and a 20-event/minute
limit per hashed session bucket. Collisions conservatively share quota. The
browser sends at most ten reports per minute. Batches contain at most 32 events,
with a two-second database budget. A nonempty background batch can retry a
100 ms writer-lock timeout twice, only before any writes. Gameplay only
attempts a non-blocking queue handoff. Failure or saturation can drop diagnostics.

Across replicas, PostgreSQL retains at most 20,000 occurrences, 2,000 summaries
and 2,000 feedback rows. Occurrences/feedback expire after 30 days and inactive
summaries after 90 days. Batch and periodic sweeps enforce retention. Fields and
JSON are bounded; lists return at most 50 rows with a composite cursor. These
are logical payload/row bounds: indexes, WAL, backups and vacuum space require
normal database capacity planning.

Monitor `rsctf_telemetry_captured_total` for admitted handoffs and
`rsctf_telemetry_dropped_total` for rejected/failed handoffs and writes. Inbox
trends describe retained, sampled occurrences, not an exhaustive failure rate.
No external exporter, replay or outgoing alert message is enabled.

Reporting, including panic capture, is best effort. Abrupt termination, OOM kills
and initialization failures may leave no incident. Proxy failures can be reported
only when the browser reaches the reporting endpoint afterward. Retain process
and proxy monitoring. An accepted report is queued, not guaranteed durable;
feedback may require a retry while the occurrence is pending or unavailable.
