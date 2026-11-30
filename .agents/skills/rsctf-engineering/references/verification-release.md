# Verification and release

## Choose evidence for the change

Use the [checks map](checks-map.md) for bounded commands and fixtures. Follow the
[local development sequence](fast-development.md#local-first-feedback-loop) from
focused reproduction through CI. Record the source revision, what ran, and skipped
or environment-dependent tests.

| Change | Evidence |
| --- | --- |
| Backend behavior, SQL, or authorization | Focused regression and Rust gates. Exercise SQL and negative permission cases against disposable PostgreSQL. |
| Player or admin UI | Typecheck, lint, tests, production build, and [browser and accessibility checks](frontend-quality.md#frontend-evidence). |
| Containers, workers, or installers | Run the actual lifecycle or preflight with the candidate image and applicable topology. |
| Polling, A&D/KotH engine, BYOC, or performance | Run the applicable [fixed-rate load checks](performance-load.md) and verify integrity. |

For topology-dependent behavior, use an isolated, hidden admin-only event on
`https://dev.1pc.tf` and clean up its resources. Restore release thresholds and
remove local diagnostic overrides before staging.

## Publish a release

For changes that affect a shipped artifact, publish automatically after the required
checks pass. Prose, comments, and tests that cannot change the artifact can skip
publication and deployment. State the scope in the handoff.

1. Before building, run `python3 scripts/check-release-versions.py` to check the
   three Rust manifests and lockfiles against both Helm version fields.
2. Run the applicable [local gates](checks-map.md) and repository conventions,
   including the Rust file-size limit, then push the verified changes.
3. Run `python3 scripts/release.py` from a maintainer checkout. The
   [release command](../../../../scripts/release.py) selects the next patch version,
   coordinates the package and chart metadata, and tags the verified commit after
   the main image passes CI. It waits for the image, Helm chart, and release assets.
   Record the published version and immutable digest.

## Verify production

Deploy that digest to every applicable `tcp.1pc.tf` replica unless the user
explicitly scoped out production. Preserve data and secrets and apply registered
forward migrations. Verify each replica's health, version, and digest, and HTTP
200 with the exact body `ok` from `/healthz`. Exercise the changed behavior and
relevant denied cases. Inspect recent logs for panics, migration failures,
restart loops, and unexpected 5xx responses. For worker or installer changes,
check the public Linux and Windows bootstrap endpoints and run their install or
preflight regression. Report deployment evidence or the specific blocker.
