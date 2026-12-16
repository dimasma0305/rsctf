# Route, policy and regression navigation

This is a reviewed starting set, not an exhaustive authorization inventory.
Follow the backend policy even when a frontend control is hidden.
Cheat detection, evidence review, VPN gates, and identity admission are mapped in
the [cheat-detection guide](cheat-detection-map.md); detection coverage is separate
from authorization coverage.
Tests named below must actually run; a source link does not establish a passing test.
The OAuth integration module also contains
`discord_browser_accepts_session_and_removes_only_state_cookie`, using
[Chromium without interception](../../../../tests/visual/oauth-cookie-browser.mjs).
It checks successful cross-site redirects, session attachment and rejection of an
unbound callback. A deployed TLS reverse-proxy smoke test is still required.

| Boundary | Route and handler | Backend policy | Regression and remaining evidence |
| --- | --- | --- | --- |
| Reset job history | [Editor router](../../../../src/controllers/edit/mod.rs) GET /api/edit/games/{id}/ad/ResetJobs | [Manager or admin check](../../../../src/controllers/edit/control_jobs.rs) and [event-scoped receipts](../../../../src/services/control_jobs/reset_history.rs) exclude raw inputs, results and worker errors. | [HTTP/PostgreSQL regression](../../../../src/controllers/api_contract/authorization_tests.rs) covers scope, access denial and pagination. |
| Team-published ZIPs | [Deployment](../../../../src/controllers/game/ad/patch_preview/activation.rs) and [download](../../../../src/controllers/game/ad/patch_preview/source.rs) | [Activity service](../../../../src/services/ad/patches/activity.rs) requires the organizer policy, starter download permission, a successful deployment, completed ticks and accepted teams in the same division. | [PostgreSQL/HTTP tests](../../../../src/controllers/game/ad/patch_preview/tests/activity.rs) check early and revoked links and the published file tree. |
| Named ZIP deployment counts | [Player activity](../../../../src/controllers/game/ad/patch_preview/activity.rs) and [organizer policy](../../../../src/controllers/edit/ad/patch_activity.rs) | [Activity service](../../../../src/services/ad/patches/activity.rs) defaults to 10 ticks for scheduled hosted ZIP starters. Only admins can enable future counts during play. Reads require finalized ticks and another accepted team in the same division. [Player access](../../../../src/controllers/game/ad/patch_preview.rs) requires visible hosted challenge and ZIP unlock. | [PostgreSQL/HTTP tests](../../../../src/controllers/game/ad/patch_preview/tests/activity.rs) cover delay, rejected settings, locked sources, wrong division and inactive participants. |
| Report challenge | [Game routes](../../../../src/controllers/game/routes.rs) → [POST /api/errors/challenge/{id}/{challengeId}](../../../../src/controllers/game/challenge_report.rs) | [Live play scope](../../../../src/services/play_scope.rs) requires current accepted membership, a live or practice event and visible challenge. | [PostgreSQL and HTTP regression](../../../../src/controllers/error_reports/tests/challenge.rs) covers access, replay, sanitization and unavailable images. [Browser fixtures](../../../../web/e2e/challenge-report.spec.mjs) cover keyboard, retry and Axe. |
| OAuth session creation | [OAuth router and callback](../../../../src/controllers/oauth.rs): GET /api/oauth/{provider}/callback → callback → callback_with_provider | Browser-bound, one-use state; provider identity verification; account activation and registration policy. [Response cookies](../../../../src/controllers/oauth_response.rs) distinguish clearing state from issuing a session. | [Real provider/PostgreSQL test](../../../../src/controllers/oauth_integration_tests.rs): discord_split_cookies_issue_a_live_session_and_rejections_never_do. Real browser/proxy cookie acceptance remains a separate test requirement. |
| Durable job visibility and cancellation | [Editor router](../../../../src/controllers/edit/mod.rs): GET /api/edit/jobs/{jobId}, GET /api/edit/jobs/operations/{operationId}, POST /api/edit/jobs/{jobId} → [job handlers](../../../../src/controllers/edit/control_jobs.rs) | authorize_job validates the caller against the owning event. Operation identity is not authorization. | [Real HTTP router/PostgreSQL regression](../../../../src/controllers/api_contract/authorization_tests.rs): covered_routes_keep_anonymous_and_wrong_event_managers_out. Includes owner and cross-event access. |
| Player container create/delete/extend | [Game router](../../../../src/controllers/game/routes.rs) → [container handlers](../../../../src/controllers/game/containers.rs) | [Game context](../../../../src/services/game_authorization.rs), division permission, [current eligibility](../../../../src/services/player_containers/eligibility.rs), and exact expected container identity. Recheck ownership after waiting for locks. | [Delete/extend regressions](../../../../src/controllers/game/containers/delete_tests.rs), including stale_conditional_delete_cannot_destroy_a_real_replacement_runtime. Direct runtime execution remains; this is not proof of delegated web operation. |

For additional routes, add a row with registration, policy owner, negative test
and any missing end-to-end evidence. Do not substitute UI fixture authentication
for server-side permission tests. The navigation checker validates these links;
it does not parse Axum routing or prove policy completeness.
