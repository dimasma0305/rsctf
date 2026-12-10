# Workflow performance

## Baseline and scope

The successful [v0.1.136 main publication](https://github.com/dimasma0305/rsctf/actions/runs/37203108162)
on 2026-10-04 took 21m45s. Rust CI took 8m16s, coverage 7m34s,
and Kubernetes added 4m06s after Rust. A frontend-only
[PR run](https://github.com/dimasma0305/rsctf/actions/runs/37205246021)
still ran Rust for 9m12s followed by Kubernetes for 4m10s, although its
frontend checks took 1m14s.

BuildKit hit the server's cargo-chef dependency cache. ARM64's own release
compilation still took 887 seconds. The changes below do not claim to remove
that cost: production retains opt-level 3, fat LTO and one codegen unit.
Native AMD64/ARM64 builds, SBOMs, provenance verification, exact-commit image
promotion, and immutable release publication remain mandatory.

## Work removed

- PRs touching only `web/` or `docs/` run their component checks plus repository
  conventions and harness contracts. Agent/protocol changes retain the server
  integration gates. Unknown/shared paths and incomplete diffs run everything.
  Diffing uses Git history, not the API's capped list of changed files.
- Report-only PRs also keep the planner, repository conventions, harness contracts
  and fail-closed aggregate, without compiling unrelated components. This applies
  only to `.github/WORKFLOW_PERFORMANCE.md`, `tests/load/README.md` and
  `tests/load/REPORT.md`, none of which is a build input. It is not a blanket
  Markdown exemption: workflows, test code, licensing, unknown paths and mixed
  changes still select their required checks. Manual/publication runs remain full.
- Engineering skill prose (`.agents/skills/rsctf-engineering/SKILL.md` and
  `references/*.md`) uses the same lightweight PR checks, including navigation
  link and coverage validation in repository conventions. Skill scripts, JSON
  data, other skill directories, and CI selector changes retain the full gate.
  Mixed changes accumulate their component requirements; moves retain both paths.
- Every manual or reusable publication run executes the full suite. The final
  `Required CI checks` job runs even after failures and rejects missing,
  cancelled, failed, or unexpectedly skipped jobs. It is suitable as a stable
  required branch check; this change does not alter repository protection rules.
- Clippy already compiles the same target/feature sets, so redundant `cargo check`
  passes are removed. Builds, tests, formatting, coverage and warnings-as-errors
  remain enforced.
- Rust CI uploads its application and library-test executables once. Kubernetes
  and isolated anti-cheat jobs consume only that same-run, same-SHA artifact,
  eliminating two additional server compilations. Artifacts expire after one day.
- Documentation uses one reusable build for CI and Pages. PRs no longer trigger a
  second standalone documentation workflow. Pages deployment stays main-only.

## Cache boundaries

Rust dependency/tool caches are warmed on main and restored by PRs. This avoids
large redundant copies under each PR merge ref. Source binaries are transferred
as same-run artifacts, never accepted as cached publication evidence.

Linux AMD64 and Windows worker release builds use the same workspace/key/flags as
main CI. Tag jobs restore but do not save caches that the next tag cannot access.
ARM64 worker builds remain native and cold until a main job exists to warm that
architecture; there is deliberately no cross-architecture cache fallback.

The [v0.1.137 worker publication](https://github.com/dimasma0305/rsctf/actions/runs/37209627663)
confirms that an extra ARM64 cache-warming job is not on this release's critical
path: native ARM64 completed in 1m34s, AMD64 in 53s and Windows in 2m10s. The
publisher then spent 12m06s waiting for the exact tagged image and its trusted
attestation, while the already-running main image build finished. This wait is
not repeated worker compilation; do not remove source/digest verification to
shorten it. After image resolution, seven serial artifact-attestation checks
took 22s. Bounded parallel verification was then measured separately with the
same subjects, signed bundle and trust constraints, as recorded below.

Four local full-subject trials, ordered serial, four workers, four workers,
serial, verified all seven actual v0.1.137 release artifacts. Serial took
29.12s/32.40s and parallel took 8.42s/9.06s: **71.6% lower mean step wall time**
(30.76s to 8.74s). Both conditions used GitHub CLI 2.102.0, identical artifact
and bundle hashes, a warmed trust-metadata cache, a two-CPU/1 GiB cgroup and a
120-second per-step limit. The independent altered-artifact and wrong-tag controls
both rejected the parallel step. Unit regressions execute the real workflow
shell and require all seven subjects, every original trust constraint, bounded
parallelism, failure propagation and complete process settlement.

Before publication, three fresh trials per condition compared four with seven
verifiers in order 4, 7, 7, 4, 4, 7. With the same subjects, bundle, CLI, warmed
metadata and resource caps, four took 7.83/8.96/8.26s and seven took
4.95/5.38/5.74s. Mean step time decreased **35.8%**, from 8.35s to 5.36s,
exceeding the predeclared 10% acceptance threshold. Both real negative controls
again rejected the step. This separate comparison does not combine percentages
from the earlier serial/four-worker trials. Its scripts, exact inputs, six
trials and controls are retained in `attestation-width.json` beside the first
experiment; both owned temporary verification fixtures were removed.

Publication now runs at most seven independent verifiers using `xargs`, one per
subject; regression tests enforce this bound and child settlement. It still
fails if any subject is missing or invalid. This reduces only the verification
step, not compiler time or image availability. Network latency affects these
local timings. The v0.1.138 tagged Actions result is recorded below, separately
from the matched local experiment. Evidence is retained in
`visual-audit-output/workflow-compiler-experiment/attestation-verification.json`.

`cargo-audit` now uses a pinned tool cache; its advisory check still runs on every
selected security job. Coverage retains its separate instrumented cache and
pinned `cargo-llvm-cov`. Frontend installs retain frozen lockfiles, age/trust
policy and pnpm's lockfile-keyed store cache.

These boundaries follow [GitHub cache scope rules](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching)
and [rust-cache's key and save controls](https://github.com/Swatinem/rust-cache).
Do not add secrets to caches or reuse PR artifacts in publication workflows.

## Verification

Run `node --test tests/load/test/ci-plan.test.mjs tests/load/test/workflow-performance.test.mjs`
and `actionlint`. Planner tests include more than 300 changed files, moves out of
shared paths, unusual filenames, unavailable history, and all aggregate failure
states. Exercise `scripts/test-kubernetes-koth-callback.sh` with
`RSCTF_K8S_TEST_BINARY` set to the just-built test executable, then run full CI.

Compare actual Actions runs with matching scope and cache state before claiming
a speedup. A dependency update that changes compiler inputs is not a controlled
before/after benchmark; retain queue time separately from job execution time.

### First verified runs

The [full optimization PR gate](https://github.com/dimasma0305/rsctf/actions/runs/37206899144)
passed in 9m28s wall time (including orchestration). Its same-run artifact consumers
passed the real Kubernetes and anti-cheat tests in 1m11s and 1m12s respectively,
versus 4m10s and 3m55s in the earlier frontend PR gate. This is observed Actions
timing, not a controlled host-performance benchmark.

The subsequent [frontend-only SHA-256 PR gate](https://github.com/dimasma0305/rsctf/actions/runs/37207679763)
passed in 1m45s wall time. React checks took 1m26s; planner, harness contracts,
repository conventions and the aggregate gate passed, while unrelated jobs were
explicitly skipped by the tested plan. Publication still requests the full suite.

Local validation passed Actionlint, 11 focused workflow tests and 482 harness
contracts (one environment-only skip). The stripped test artifact emitted the
actual policy locally. Kind bootstrap on the shared host was blocked before the
application tests by an exhausted fsnotify/inotify resource limit in containerd;
the owned clusters were removed without changing host limits. The clean GitHub
runner's real Kubernetes gate subsequently passed.

## Second pass: remove serial critical-path work

The [v0.1.137 publication](https://github.com/dimasma0305/rsctf/actions/runs/37208869415)
took 26m43s for CI and images. This dependency-update run is not a controlled
comparison with v0.1.136. Its Rust job spent 6m05s in Clippy before starting
the 7m33s application build and 2m53s Docker/test compilation stage. The
server's native jobs started about three minutes after the companion jobs started
because of an unnecessary job dependency. ARM64 spent 3m01s cooking changed
dependencies and 15m08s compiling the application.

The next candidate removes those serial dependencies without changing production
compiler settings:

- Formatting/Clippy run beside compilation, with a separate metadata cache so
  concurrent jobs cannot overwrite one another's cache contents. Both jobs remain
  mandatory in the fail-closed aggregate. Build prepares application binaries and
  then all test targets before running the same test suites.
- Native server and companion builds start together. The intermediate server is
  tagged `build-<sha>`, never accepted as the public `sha-<sha>` release candidate.
- After both builds and full CI succeed, `deploy/Dockerfile.release` attaches the
  immutable companion reference using metadata only. No filesystem instruction,
  target executable, emulation, Cargo build, or frontend build runs in assembly.
- Assembly regenerates SBOM/provenance for both platforms. Verification compares
  base/assembled filesystem layers and unrelated runtime config, checks both
  revisions/versions and companion metadata, then attests and promotes only the
  assembled digest. Tag publication still requires that exact main attestation.

Parallelism does not make the 15-minute Rust release compilation disappear, and
a new lint cache is cold on its first run. Distinguish cache-hit image builds
from runs whose application source actually changed.

### Observed full CI result

The [second optimization PR gate](https://github.com/dimasma0305/rsctf/actions/runs/37220491931)
passed in **9m17s** from workflow creation to completion on 2026-10-04. All 16
selected checks passed. Rust compilation/tests took 6m23s and the parallel lint
job took 6m27s (Clippy itself 5m57s with a cold lint cache). Coverage/database
checks took 7m49s, including all 431 selected database regressions and 57.35%
line coverage, above the unchanged 40% floor. Kubernetes and isolated anti-cheat
checks passed in 1m53s and 1m19s after the Rust artifacts were available.

This is observed CI latency, not a controlled percentage improvement over the
dependency-update run. It does not include image compilation, tag publication,
or production deployment. PR #167 was merged as `4ac18dea`; the first main image
validation, [run 37221124219](https://github.com/dimasma0305/rsctf/actions/runs/37221124219),
passed in **9m43s**, including full CI, both native images, assembly, verification
and main-image attestation. Metadata assembly itself took 23 seconds. That run
reused the unchanged v0.1.137 application compilation layer, so its duration must
not be presented as the cost of compiling changed Rust. Its verified main digest
is `sha256:517f532b0b4cc4b8c1064ef4cc95d258e8274baa67a901f59564615156f9daf5`;
this is not a new tagged release or a production deployment.

### Local findings, not an Actions speedup claim

Combining the initial application and test-target compilations was rejected:
the two large `rustc` processes exceeded the local 12 GiB cgroup limit. The
application-first order reuses dependency parallelism while avoiding simultaneous
code generation of the full library and its test harness. Do not raise shared-host
limits or disable tests merely to improve a workflow timing.

Metadata-only assembly with pinned BuildKit 0.32.2 and Syft scanner 1.12.0 passed
an unpublished local AMD64/ARM64 OCI export. Both platforms retained all nine
filesystem layers and the full original runtime config, including Docker's
healthcheck extension, while generating 155-package SBOMs and SLSA provenance.
The exact workflow verification shell also passed against the existing immutable
release. GitHub execution subsequently passed as recorded above; the v0.1.138
publication and production verification below complete the tagged-release gate.

## Third pass: bounded test concurrency and lightweight orchestration

The frontend test runner now honors the existing `RSCTF_FRONTEND_WORKERS` limit
(integer 1 through 4). Its local default remains two; CI requests four on its
standard four-core Linux runner. Invalid settings fail before compilation, and
test discovery, per-file process isolation, and failure propagation are unchanged.

Four matched local full-suite trials, ordered **2, 4, 4, 2** workers, all passed
722 application tests and 35 visual-harness contracts, with no failures, skipped
tests or cancellations. Two-worker trials took 54.82s and 52.77s; four-worker
trials took 31.58s and 30.87s: approximately **42% lower mean local wall time**.
Both conditions used the same source and installed dependency hashes, Node
24.8.0, pnpm 11.22.0, an isolated 400% CPU quota and 8 GiB memory cap, through
`scripts/bounded-frontend.sh`. This comparison includes test bundling and pnpm
startup, but not dependency installation. No other local compilation overlapped.
The normal local CPU quota is still 150%; the 400% setting was only the matched
CI-shaped experiment. These local timings are not a claim about CI's pinned
Node 22/pnpm 11.8.0; its clean-room gate remains required.

To repeat each condition on an otherwise idle compile slot:

```sh
RSCTF_FRONTEND_CPU_QUOTA=400% RSCTF_FRONTEND_WORKERS=2 scripts/bounded-frontend.sh test
RSCTF_FRONTEND_CPU_QUOTA=400% RSCTF_FRONTEND_WORKERS=4 scripts/bounded-frontend.sh test
```

Only five short, unprivileged Git/Node/API bookkeeping jobs move to `ubuntu-slim`:
CI planning and aggregation, image preparation, shared release-source validation,
and the fresh-release check. Each retains its five-minute timeout and existing
fail-closed policy. Compilers, service containers, Docker builds, integration
tests and signing/promotion jobs remain on their existing full runners. The
[runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)
documents the single-core container runner's limits, and its
[image manifest](https://github.com/actions/runner-images/blob/main/images/ubuntu-slim/ubuntu-slim-Readme.md)
includes the required Git, Node, shell and GitHub CLI tools. Local planner and
aggregate tests also passed under a one-CPU, 1 GiB cgroup. Actual Actions startup
latency must be observed; shorter queue time is not guaranteed.

The [third optimization PR gate](https://github.com/dimasma0305/rsctf/actions/runs/37222365230)
passed all 16 selected checks in **9m01s** on 2026-10-04; PR #168 merged as
`54c45030`. React checks took 56s, including a 23s test step and 14s build.
Coverage/database checks remained the critical path at 7m57s, including all
431 selected database regressions. Rust compilation/tests took 6m14s; its
parallel lint job took 2m11s after the separate main lint cache had been warmed.
The slim planner/aggregate jobs took 8s/7s. These are actual Actions observations
on different runners, not a controlled percentage comparison. No checks were
removed, and this PR run does not measure image compilation or deployment.

## Release compiler experiment: faster candidates rejected

Four matched cold-target builds used the same v0.1.137 source, release builder
digest, Rust 1.97.1, two-core quota and 12 GiB limit. All completed without warnings:

| Release profile | Wall time | Sampled peak memory | Server binary bytes |
| --- | ---: | ---: | ---: |
| Fat LTO, one codegen unit (current) | 20m06s | 7,229 MiB | 60,631,568 |
| ThinLTO, one codegen unit | 18m50s | 7,057 MiB | 63,483,536 |
| ThinLTO, sixteen codegen units | 16m41s | 6,634 MiB | 85,115,984 |
| ThinLTO, sixteen units only for `rsctf` | 15m40s | 6,462 MiB | 105,268,776 |

ThinLTO alone improved wall time by only 6.3%, below the experiment's predeclared
10% threshold, so it was rejected. The partitioned candidate improved this first
cold trial by 17.0%, but its binary is larger and runtime effects are unverified.
Neither compiler candidate is applied to the production profile. Warm-source
confirmation and three paired fixed-arrival-rate runtime trials are required
before accepting one; all existing test/security/release gates remain mandatory.

Warm-source confirmation then passed in reversed order: ThinLTO/sixteen units
took **11m28s**, followed by fat/one unit at **14m43s**, a **22.1%** reduction.
Only the root package outputs were invalidated in each task-owned target;
dependencies were retained. Both rebuilt the real application with zero warnings
and reproduced both cold-build binary hashes exactly. This passes the compile
threshold, not the runtime acceptance gate.

The actual pinned release builder uses Rust 1.97.1, while host/CI use 1.98.0.
Both sides of this experiment use the former; comparing builds across those
versions would confound the result. Cargo timings identified the mechanism:
partitioning reduced the root library stage from 501s to 280s, while the final
server link/code-generation stage increased from 379s to 405s. This is a local
compiler experiment, not a prediction that a GitHub publication now takes 16m41s.
Those contrasting stages justify one additional scoped candidate: partition
only package `rsctf`, retaining one codegen unit for dependencies. It is a
predeclared experiment, not an applied profile. That cold build completed in
940.37s, **22.1%** below the fat-LTO control, with zero warnings. It grew the
binary further instead of reducing it. Its warm-source repeat then completed in
**10m15s**, **30.3%** below the matched fat-LTO repeat, with zero warnings and
both cold-build binary hashes reproduced exactly. It is faster than global
ThinLTO/16 under both measured compile conditions, but strict runtime acceptance
remains necessary. No production compiler profile has changed.

The root-only partition candidate was subsequently **rejected** by its three
paired runtime trials. All six fixed-rate runs passed functional, health and
fixture-integrity checks, but the candidate increased mean application CPU by
**5.91%**, sampled peak memory by **16.68%**, and the mean KotH timeline p95 by
**5.47%**. The predeclared maximum regressions are 5% for CPU and every endpoint
p95, and 10% for peak memory. Faster compilation does not override those gates.
The previously compiled global ThinLTO/16 fallback then completed three fresh
alternating baseline/candidate pairs. All six runs passed their functional,
health and integrity checks, but mean CPU increased **7.48%**, Jeopardy scoreboard
p95 **6.33%**, and KotH timeline p95 **5.53%**. Memory improved by 9.14%, which
does not cancel the failed CPU/latency gates. This fallback is also **rejected**;
production retains opt-level 3, fat LTO and one codegen unit. Rejected measurements
are retained, not relabeled or reused as successful results. Full conditions and
the load-harness corrections are in
[the load report](../tests/load/REPORT.md#release-compiler-runtime-acceptance--4-october-2026).

### Additional cache and database checks

An exact-version `cargo-chef prepare` inspection confirmed that the root package
version is already normalized to `0.0.1` in both the generated manifest and lock.
Do not add another version-rewriting layer: application version bumps alone do
not change those dependency-recipe fields.

That normalization deliberately stops at dependency preparation. The application
build embeds its package version and a fingerprint over `Cargo.toml`, the lockfile,
`build.rs` and `src/`; split-role topology compatibility uses that exact fingerprint.
Reusing a prior-version application binary would change the existing version and
replica-identity contract, not merely improve a cache key. This pass preserves that
contract and only promotes verified same-commit application images.

The GitHub cache inventory at 18:37 UTC contained 150 entries totaling about
10 GiB: 5.95 GiB Rust caches, 3.73 GiB BuildKit data and 0.32 GiB other data.
About 2.7 GiB consisted of older Rust dependency-key variants, while current
main caches were successfully reused by PR #168. Being near the cache quota is
not, by itself, evidence of active-cache thrashing. No cache entries or repository
storage limits were changed during this audit.

The pinned [rust-cache implementation](https://github.com/Swatinem/rust-cache/tree/f0d9c3887740aee45f6153b24b3a6b815192ec16)
already excludes incremental/workspace outputs by default and restores compatible
dependency caches across lockfile changes. Whole-workspace caching was not enabled
without a demonstrated benefit: it would add large project outputs and does not
eliminate compilation when application sources or release versions change.

The PR #168 Rust timeline also bounds the benefit of splitting out yet another
test job: Docker retry and normal test execution took only 5s and 9s, while
same-run artifact staging/upload took 4s and 6s. A new downstream test job would
add its own startup, checkout and artifact download. No measured net gain justifies
that extra split; the expensive 2m12s/2m45s application/test-target compilation
remains separate from Clippy and its tested binaries are already shared.

Four isolated PostgreSQL storage trials, ordered disk, tmpfs, tmpfs, disk,
each passed the exact same 431 database tests without failures or skips. Disk
trials took 212.96s/212.18s; a 2 GiB tmpfs took 206.44s/204.72s. The mean
improvement was only **3.3%**, below the predeclared 10% threshold, so this
candidate was rejected and CI retains its existing storage configuration.
All trials used PostgreSQL 18.6, identical test-binary and selection hashes,
equal resource caps, and `fsync`, `full_page_writes` and `synchronous_commit`
enabled. Setup took about two seconds per trial and was recorded separately.
All exact disposable service containers and disk volumes were removed after
the trials; development and production databases were not part of this test.

### Isolated database partitions: full local instrumentation proof passed

Four further trials used the exact same executable and 431-case selection,
ordered serial, two partitions, two partitions, serial. Serial tests took
211.65s/213.62s; two serial partitions took 113.28s/114.63s: **46.4% lower
mean test wall time**. Including service setup, sampling completion and cleanup,
mean elapsed time fell from 217.45s to 120.85s (**44.4%**). These are matched
local measurements, not a claim that the current GitHub workflow is faster yet.

The partitions contain 216 and 215 exact test names. Each has its own disk-backed
PostgreSQL and Redis instance; aggregate CPU/RAM caps remain equal to serial.
Separate Redis database numbers would not suffice because one existing test
intentionally disconnects Pub/Sub clients server-wide. All four runs passed
every expected case, with zero failed/skipped/duplicate cases or sampling errors,
enabled PostgreSQL durability, and verified cleanup of every owned container
and volume. Development and production services were untouched.

The instrumented path proved that default-suite coverage and both partitions'
profiles are retained and merged before CI was changed. The all-target selection,
ten existing environment exclusions and 40% line-coverage floor stay unchanged.
The bounded local Cargo wrapper now honors an explicit `RUSTC_WRAPPER` (including
an empty opt-out) instead of replacing a coverage wrapper with sccache. Its
regression reproduces the previous conflict even on hosts without sccache;
default caching and the shared CPU/RAM/build-lock limits remain intact.

The isolated LLVM 22.1.8/Rust 1.98.0 known-case proof passed: serial and partitioned
execution both covered all six functions and eighteen lines, with identical
summaries and unchanged default-profile hashes. Removing one partition's profile
made the 100% test gate fail; restoring it made the gate pass. This validates the
coverage toolchain/merge mechanism, independently of the full RSCTF suite.

The full all-feature/all-target proof then passed **1,809 default tests and 431
database tests**. Serial and partitioned execution produced identical coverage:
104,650/182,461 lines (57.3547%), 8,221/16,615 functions and identical per-file
counts. All eight executable targets were discovered, including zero-ignored-case
targets. The 61 existing raw profiles retained their exact hashes, and each of the
two partitions supplied its own new profile. Serial-only profiles were moved
outside the report target before evaluating the candidate, so they could not
mask missing coverage. The instrumented database stage took 121.42s versus
212.17s serial; this single functional confirmation is separate from the four
matched uninstrumented timing trials above.

The promoted `scripts/coverage/` implementation was then exercised again with
fresh services. Discovery through the exact `show-env --export-prefix`/Bash
transport reused the instrumented executables in 0.86s without recompiling the
application. All 431 cases passed in 120.18s, and every per-file coverage summary
and all totals exactly matched the serial reference. Both service pairs and
their disk volumes were removed. The new process/partition regressions cover
missing/duplicate tests, incomplete Cargo output, missing/changed profiles,
shared services, timeouts, output limits, cancellation and descendant cleanup.

CI now keeps the original concurrent default coverage build, then discovers the
same all-target/all-feature/locked executables and runs two serial partitions
against separate PostgreSQL and Redis servers. The final report uses the
unchanged exclusions and 40% floor. The pinned tool's `report` subcommand rejects
build-selection flags such as `--all-features`; those remain on compilation, not
reporting. A first local report-only invocation exposed this CLI distinction;
the successful tests/profiles were retained and the corrected report verified
them without rerunning compilation.

The [fourth optimization PR gate](https://github.com/dimasma0305/rsctf/actions/runs/37233050429)
passed all 16 selected checks in **7m39s** on 2026-10-04; PR #169 merged as
`06dd6c75`. Coverage/database checks took **6m41s**, versus 7m57s in the previous
PR run. All 431 selected database cases passed, default coverage profiles were
retained, both partitions contributed new profiles, and line coverage remained
57.35%, above the unchanged 40% floor. Rust compilation/tests took 5m45s,
parallel lint 2m03s, and React 1m25s.
The same-artifact Kubernetes and isolated anti-cheat consumers took 1m23s and
1m22s. These are observed Actions durations on different runners/cache states,
not a controlled percentage speedup or a measurement of image publication and
production deployment.

## Verified publication and closing audit

The [v0.1.138 full PR gate](https://github.com/dimasma0305/rsctf/actions/runs/37237466790)
passed all 16 selected checks in **9m39s**. Its
[main image publication](https://github.com/dimasma0305/rsctf/actions/runs/37238164617)
then passed in **19m26s**, including the full reusable quality suite, native
AMD64/ARM64 builds, metadata-only assembly, SBOM/provenance and attestation.
Unlike the earlier 9m43s cached publication, this run compiled the changed
application: AMD64 Cargo took **13m58s**, ARM64 **15m18s**, both without Rust
warnings. Both architectures reused the cargo-chef dependency layer.

The [tagged release](https://github.com/dimasma0305/rsctf/actions/runs/37238790479)
passed in **10m53s**, overlapping the main image build. Its publisher spent
**7m47s** resolving and verifying the exact tagged image; all seven artifact
attestations then verified in **4s**. The Helm publication passed in 36s.
These durations are observations, not controlled percentage improvements, and
overlapping workflows must not be added together. From main workflow creation
to completed release publication, elapsed time was **20m24s**, excluding rollout.

Release `v0.1.138`, source `93bddb44e6b3f12f0e92f96904df698cd138cf1c`, was deployed to
all four applicable production containers using the one immutable image:

```text
ghcr.io/dimasma0305/rsctf@sha256:feec2a7e07632ab00f01a0b4c9403b897537778d5d4df42fe37fe1d631678af7
```

The 22:36 UTC recheck on 2026-10-04 verified matching version, revision, image
digest and binary hash on all four healthy containers, with zero restarts.
`/healthz` returned HTTP 200 and exactly `ok`; public pages and their actual module
asset loaded; anonymous admin access returned 401. Both public worker installers
matched the reviewed source byte-for-byte. Linux syntax/help checks passed;
Windows installer validation passed in Windows CI. Both log streams were checked
for panic, migration errors and unexpected 5xx. PostgreSQL/Redis container IDs,
start times and mounts were unchanged. Database and file backups were retained.

The final [CI-selection implementation PR](https://github.com/dimasma0305/rsctf/pull/171)
also passed its [full 16-job gate](https://github.com/dimasma0305/rsctf/actions/runs/37240447681)
in **8m05s** before merge. All 431 database cases passed, 13 default coverage
profiles were retained, both partitions supplied new profiles, and line coverage
remained 57.35%. Its local harness passed 521 tests with one existing
environment-only Traefik skip; 18 focused planner/workflow tests and Actionlint
also passed. The previous planner's unnecessary full selection was reproduced.
This PR changes only CI selection, its tests and this report; none is an input to
the application, agent, installer or deployment bundle. It therefore needs no
new application release, and production remains the verified v0.1.138 digest.

The subsequent report-only [PR #172](https://github.com/dimasma0305/rsctf/pull/172)
verified that routing in a real [Actions run](https://github.com/dimasma0305/rsctf/actions/runs/37241076472):
**55s** from creation to completion. All four unconditional checks passed;
the twelve unrelated component jobs were explicitly skipped according to the
plan. Repository conventions took 43s, harness contracts 32s, planning 9s and
aggregation 8s, with independent jobs overlapping. This is the report-only path,
not a claim that a full Rust or release workflow takes 55 seconds.

The final cache audit found current main caches being read by PR #171 for server,
coverage, lint, audit, BYOC, and both worker platforms. No user cache was deleted
and no cache quota or paid runner was added. Temporary compiler-runtime and
coverage containers, volumes and networks were confirmed absent; read-only
database checks also confirmed removal of the two owned events and their
synthetic users/teams.

The remaining release critical path is application code generation, not a missed
dependency cache or repeated quality workflow. The faster compiler candidates
failed the unchanged runtime gates; tmpfs failed its improvement threshold.
Extra worker-cache warming and another downstream test job have no demonstrated
critical-path benefit. This audit does not claim a universal minimum build time:
runner capacity, future source changes and new measured compiler approaches can
change that boundary. It retains the current tests, coverage, runtime performance
and publication trust requirements.

## Native linker and CI debug-information follow-up — 5 October 2026

The [native ARM64 linker experiment](https://github.com/dimasma0305/rsctf/actions/runs/37254682530)
used the exact pinned Rust 1.97.1 release builder, v0.1.138 application inputs,
four CPUs and 12 GiB. Production remained at opt-level 3, fat LTO, one codegen
unit and panic unwinding. One compilation supplied identical final server
objects to GNU BFD 2.40 and Rust's bundled LLD 22.1.6. After one warmup per
linker, three alternating measurements each gave:

- BFD: **2.149 / 2.159 / 2.194s**, mean **2.167s**.
- LLD: **0.324 / 0.339 / 0.323s**, mean **0.329s**.

LLD saved **1.839s at the external-link step**. Root-package compilation took
988.385s after subtracting the extra replay time; even removing the original
2.207s external link entirely would save only **0.223%** of that work. LLVM
code generation and fat LTO are not the external linker. This candidate fails
the predeclared 10% build-improvement threshold; production therefore retains
its current linker. No whole-build or runtime improvement is claimed, and
there is no reason to add another linker dependency just for this result.

All eight replay outputs reported the expected version and validated the
example event's nine challenges without errors or warnings. Their ELF reports
retained AArch64, RELRO, immediate binding and non-executable stacks. The build
had no Rust warnings. These are independent feasibility checks, not a substitute
for the fixed-rate runtime trials a qualifying production candidate would need.

The initial attempt failed before compilation because a capability-dropped root
container could not write the runner-owned bind mount. A local before/after
reproduction verified matching the runner UID/GID with a disposable Cargo home;
the corrected native run above passed. That failed setup is not a timing sample.

`Native linker experiment` is now manual-only: ordinary PRs and publication do
not run an extra native compile. Its read-only token cannot publish images;
experimental binaries are neither cached, uploaded nor used by release jobs.
The [initial full quality gate](https://github.com/dimasma0305/rsctf/actions/runs/37254682593)
passed all 16 jobs in 9m10s. This validates the experiment harness, not a new
workflow speedup. Raw logs and the controlled-comparison protocol are retained
under `visual-audit-output/workflow-debug-linker/`.

The separate CI-debug experiment compared the existing `debug=1` with
`CARGO_PROFILE_DEV_DEBUG=line-tables-only`. Both used Rust 1.98.0, the same
v0.1.138 sources/lockfile and all-feature application builds, two CPUs, 12 GiB,
two Cargo workers, disabled incremental compilation and no compiler wrapper.
Dependencies were already downloaded; each condition had its own initially
empty target. The order was baseline cold, candidate cold, candidate warm,
baseline warm; warm trials cleaned only package `rsctf` in their owned targets.

| Application build | Existing debug=1 | Line tables only | Observed reduction |
| --- | ---: | ---: | ---: |
| Cold target | 854.94s | 841.57s | 1.56% |
| Dependencies retained, root rebuilt | 175.54s | 172.29s | 1.85% |

All four builds passed without warnings and reported v0.1.138. The baseline
warm rebuild reproduced its cold binary SHA-256 exactly. The candidate reduced
server binary size from 644,196,472 to 433,605,240 bytes, but failed the
predeclared **10% compilation-improvement threshold in both conditions**.
These are one sample per condition, not a statistically established speedup,
and exclude cache transfer, tests and GitHub orchestration. The experiment
stops at this feasibility gate: no full candidate coverage or runtime claim
is made, and neither the active CI profile nor production profile changes.

The committed follow-up consists only of a manual diagnostic workflow, its
experiment scripts/tests and this report. None enters the application image,
worker artifacts, installer or deployment bundle, so no new production release
is needed. The 02:41 UTC read-only check on 2026-10-05 confirmed all four
containers still healthy on the v0.1.138 digest recorded above, zero restarts,
and exact HTTP 200 `healthz=ok`. These measurements do not change the previously
reported CI/publication timings or claim that further optimization is impossible.

Final local verification passed both focused benchmark contracts, Actionlint,
Bash syntax checks and the full harness: 523 passes, zero failures and one
existing environment-only skip. The approximately 8.5 GB of task-owned compiler
targets were then cleaned through the bounded wrapper, after retaining timings,
ELF metadata, hashes and logs. Existing developer caches were not touched.

## Research-backed compiler-profile follow-up — 5 October 2026

This follow-up tests profile changes against frozen v0.1.138 source at
`386ca669a6fce3bd702ab27b8b03d167e79b9ba7`. Protocol, input hashes, commands,
logs, binary identities and Cargo timings are retained under
`visual-audit-output/workflow-profile-research/`. No candidate is accepted on
an upstream benchmark alone.

### CI dependency optimization level

The [Cargo profile documentation](https://doc.rust-lang.org/cargo/reference/profiles.html#overrides-and-generics)
notes that opt-level 1 permits sharing monomorphized generics across crates,
whereas levels 2/3 do not. Compare the current dev dependency level 2 against
level 1, keeping application opt-level 0, debug=1, Rust 1.98.0, two CPUs,
12 GiB, two Cargo workers, disabled incremental compilation and no compiler
cache wrapper. Both conditions use initially empty targets and already-downloaded
dependency sources. All builds run through the bounded wrapper with warnings
denied. Warm trials clean only package `rsctf`, retaining dependencies.

| Application build | Dependency level 2 | Dependency level 1 | Observed reduction |
| --- | ---: | ---: | ---: |
| Cold target | 834.50s | 698.19s | 16.33% |
| Dependencies retained, root rebuilt | 182.78s | 183.25s | -0.26% |

Order: baseline cold, candidate cold, candidate warm, baseline warm. All four
builds passed without warnings, reported the expected version and validated the
nine bundled example challenges. Within each condition the warm server and
sensor binaries reproduced their cold SHA-256 hashes exactly. The cold root
library took 168.98s versus 165.89s, so most cold-build savings occurred before
the application library, not in its generic/code-generation work.

This is one sample per condition, not a statistically established speedup.
The promising cold reduction did not reproduce as a >=10% improvement in the
dependency-cached application rebuild. The candidate fails the predeclared
warm-build feasibility gate; full candidate test/coverage comparisons were not
run, and the active dev/test profile remains unchanged. These timings exclude
dependency download, cache transfer, test execution and GitHub orchestration;
they are not complete workflow timings.

### Fat LTO with multiple codegen units

Compare one and four codegen units with fat LTO retained, using the pinned
Rust 1.97.1 release builder, two CPUs, 12 GiB, two workers and unchanged
opt-level 3, stripping and panic unwinding. The compiler container has no
network access or additional capabilities. Sixteen units is the bounded
fallback if four does not meet the >=10% cold and warm compile gates.

Initial cold samples took **1214.38s** (one unit) and **1117.39s** (four), a
**7.99%** reduction, below the gate. Both passed with zero warnings, the expected
version and nine valid example challenges. The four-unit server grew from
60,631,632 to 70,259,792 bytes (**15.88%**). This does not establish a runtime
regression, but binary size and compiler time are not runtime acceptance.

Cargo timings explain why partitioning did not yield a proportionate total
reduction: the root library fell from 506.76s to 279.15s, while the final server
binary stage increased from 374.24s to 530.15s. Library frontend time was nearly
unchanged (121.67s / 122.80s); its code-generation span fell from 385.09s to
156.35s. Live compiler arguments confirmed that Cargo already uses
`linker-plugin-lto` for the library; adding that flag is not a new optimization.

The reversed-order warm comparison took **802.48s** (four units) and **877.13s**
(one), an **8.51%** reduction. Both reproduced their cold server/sensor hashes
exactly and again passed version and nine-challenge validation with zero warnings.
Four units therefore fails both predeclared compile feasibility gates; it does
not advance to runtime acceptance.

The sixteen-unit fallback's cold build took **1207.64s**, only **0.56%** below
the one-unit baseline and therefore below the same 10% gate. The library took
277.11s, effectively the same as four units, while the final server stage rose
to 621.47s. Its server is 74,125,648 bytes. It passed with zero warnings and the
same executable/schema validation, but does not qualify for runtime acceptance.

The final sixteen-unit warm build took **883.95s**, **0.78% slower** than the
877.13s baseline. It passed with zero warnings and reproduced both cold binary
hashes exactly. Neither release candidate passes the compile feasibility screen;
no additional warm series, runtime acceptance load, or full candidate release gate
was started. The prepared runtime harness is not evidence of a completed load test.

All ten application builds in this follow-up passed executable/version/challenge
validation without warnings. No active Cargo profile or workflow changed.
These are single matched samples on a shared x86_64 KVM host, with two CPU quota
and two compiler workers, not exclusive cores or a native GitHub runner. They are
not statistically established speedups and do not establish performance under
different runner parallelism. No runtime-performance claim follows from rejected
compiler settings or binary size alone. Production remains unchanged.

### LLVM code-volume diagnostic

After both profile families failed their feasibility gates, the predeclared
fallback followed the [Rust Performance Book's LLVM IR guidance](https://nnethercote.github.io/perf-book/compile-times.html#llvm-ir).
The analyzer was [cargo-llvm-lines 0.4.48](https://github.com/dtolnay/cargo-llvm-lines/tree/d08bcd4d116abfea9e50141d5d68aae6a120e868),
pinned to commit `d08bcd4d116abfea9e50141d5d68aae6a120e868` under its
MIT/Apache-2.0 license. Its signed tag was verified by GitHub, source and lockfile
were inspected, and installation used the bounded wrapper into a task-local
prefix. A known three-function fixture first verified its four-line count and
aggregation of two generic instantiations.

The same Rust 1.97.1 release builder emitted the root library's diagnostic IR
with `--emit=llvm-ir -Cno-prepopulate-passes -Cpasses=name-anon-globals`.
The analyzer reported **12,037,960 counted IR lines across 244,488 function
instantiations**, matching an independent streaming check. These are code-volume
proxies, not per-function compilation time or runtime CPU measurements. The
173.59s instrumented emission and 4.35s analysis are diagnostic costs, not an
alternative release-build speedup.

| Large project-owned async body | Counted IR lines |
| --- | ---: |
| [`services::cron::run_jobs`](../src/services/cron/mod.rs#L221) | 22,214 |
| [`game::containers::perform_create_container`](../src/controllers/game/containers.rs#L136) | 14,753 |
| [`game::submit::submit`](../src/controllers/game/submit.rs#L249) | 12,298 |
| [`services::git_sync::import_manifest_inner`](../src/services/git_sync/mod.rs#L192) | 12,222 |

Even the largest individual body accounts for only **0.18%** of the counted
total. This evidence does not support promising a large compile-time reduction
from rewriting one function. A separately measured follow-up could investigate
async/type-heavy boundaries or repeat the profile comparison on the actual
runner, preserving behavior and release/runtime gates. No speculative source
refactor or extra compiler flag was introduced here.

### Verification and retained evidence

The focused harness checks passed all 20 tests. The full load-harness contract
suite passed **523 tests**, with zero failures and one existing opt-in real
Traefik upload test skipped because `RSCTF_TEST_TRAEFIK_IMAGE` was not configured.
These validate the harness, not candidate backend behavior or runtime performance.
Node syntax checks and `git diff --check` passed. Since no candidate was accepted
and the only tracked change is this report, full application/frontend gates and
an artifact release are not required for this follow-up.

All ten server/sensor executables, timing reports, logs, protocols, tool/input
hashes and the compressed diagnostic IR are retained in the local evidence
directory. Executable copies and the IR compression round trip were verified
by SHA-256 before cleaning the six task-owned Cargo targets through the bounded
wrapper. Existing developer caches and production resources were untouched.
The only committed change is prose; no new production deployment is required,
and this follow-up does not reduce the previously reported GitHub workflow time.

The 06:05–06:06 UTC read-only production check on 2026-10-05 returned HTTP 200
with exact `healthz=ok`. All four containers were healthy with zero restarts,
reported v0.1.138, and retained
`ghcr.io/dimasma0305/rsctf@sha256:feec2a7e07632ab00f01a0b4c9403b897537778d5d4df42fe37fe1d631678af7`.
The preceding 15 minutes of available container logs had no matching panic,
migration-failure or HTTP-5xx diagnostics; those logs were sparse (two lines).
