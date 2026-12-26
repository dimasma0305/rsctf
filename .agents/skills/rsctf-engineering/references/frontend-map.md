# Frontend ownership and discovery

Start with the feature row in [application-map.md](application-map.md). Read
[frontend-quality.md](frontend-quality.md) for required UI/accessibility rules.

## Routes and composition

Connection tools uses [EventConnections.ts](../../../../web/src/utils/EventConnections.ts)
and the existing participant-visible game challenge catalog to identify A&D/KotH
target networking independently of the API tunnel-proof setting. Both navigation
entry points share [WsrxManager.tsx](../../../../web/src/components/WsrxManager.tsx).
[VpnAvailability](../../../../web/src/components/VpnAvailability.tsx) checks
`adVpnEnabled` from client config. [Event readiness](../../../../web/src/utils/EventReadiness.ts)
combines it with organizer-only challenge runtime diagnostics.

[ChallengeWorkspace](../../../../web/src/components/competition/ChallengeWorkspace.tsx)
keeps the player's search and team ZIP previews in memory while navigating
within an event. Unlock input stays on the Challenges page.
[ChallengePanel](../../../../web/src/components/ChallengePanel.tsx) keeps the challenge type and
Unsolved filters in per-event tab storage. When a filter hides the open challenge,
the detail panel offers to clear the filters. Closing it returns focus to the
opener or the search field. [ChallengeToolbar](../../../../web/src/components/competition/ChallengeToolbar.tsx)
dismisses Filters when the challenge moves into a drawer or dialog. Escape and
Reset inside Filters return focus to the toolbar button even if the layout changes
while Filters is open.
Resetting in the list focuses search.
The [browser checks](../../../../web/e2e/challenge-report.spec.mjs) cover separate
tabs, Back navigation, resizing and keyboard focus.
[ServiceReplacement](../../../../web/src/components/competition/ServiceReplacement.tsx)
owns the active deployment, reset or rollback on the hosted card. Keep
receipt polling alive across history selection changes. Revalidate service
state after completion and let revision reads finish independently.
[ServiceCooldown](../../../../web/src/components/competition/ServiceCooldown.tsx)
displays separate deployment and reset deadlines. The server allows rollback
through both deadlines when a previous image is available.

The A&D Toolkit's example request/response live in
[AdSubmissionExamples.ts](../../../../web/src/utils/AdSubmissionExamples.ts), with
shared JSON checked against the Rust flag grammar. Event SSH guidance uses
[AdToolkitAccess.ts](../../../../web/src/utils/AdToolkitAccess.ts) and the existing
route-owned state. [AdPatchHistory](../../../../web/src/components/competition/AdPatchHistory.tsx)
owns the immediately visible saved-revision build status; expanded history
reuses that status owner instead of adding another poller for the same revision.

[WithGameEditTab](../../../../web/src/components/admin/WithGameEditTab.tsx) owns event navigation and header actions.
[EventTeamsEmpty](../../../../web/src/components/admin/EventTeamsEmpty.tsx) connects operations and writeup review to team registration.
[Information](../../../../web/src/pages/admin/games/%5Bid%5D/Info.tsx) groups the summary, description and poster under Event page and submission requirements under Writeup settings.
[Overall weights](../../../../web/src/components/admin/OverallWeightsSetting.tsx) edits format percentages. The [Overall scoreboard](../../../../web/src/components/CombinedScoreboardTable.tsx) displays effective shares from the server.

For live bonus removal, trace the [Super Admin dialog](../../../../web/src/components/admin/RemoveBloodBonus.tsx),
[preview contract](../../../../web/src/utils/BloodPreview.ts), [standings projection](../../../../src/controllers/game/combined_scoreboard/bonus.rs)
and [locked audit transaction](../../../../src/controllers/edit/games/bonus.rs). Keep this exception separate
from ordinary event settings. The [workspace journey](../../../../web/e2e/event-workspace.spec.mjs)
covers expiry, keyboard review and lost replies.
[Teams](../../../../web/src/pages/admin/games/%5Bid%5D/Review.tsx) loads the roster when a team expands.
The [event workspace journey](../../../../web/e2e/event-workspace.spec.mjs) checks roster layout, settings drafts, direct links, empty states and keyboard focus.

The [first-game guide](../../../../web/src/pages/admin/games/%5Bid%5D/Setup.tsx)
connects simple challenge creation, saved-answer testing, readiness and sharing.
[SampleGameButton](../../../../web/src/components/admin/SampleGameButton.tsx)
retains both mutation identities when the challenge step must be retried.

Challenge execution placement is edited by
[RuntimeProfileSelect.tsx](../../../../web/src/components/admin/RuntimeProfileSelect.tsx).
It consumes the administrator-owned catalog returned with challenge details;
ordinary saves preserve running instances, while replacement has a destructive
confirmation. [runtime-profiles.mjs](../../../../tests/visual/runtime-profiles.mjs)
checks the real editor payload/locks and the event landing badge's icon spacing.
The A&D challenge list links to [AdminTeamPatching.tsx](../../../../web/src/components/admin/AdminTeamPatching.tsx),
which owns the hosting and SSH controls and selects the hosted starter ZIP or BYOC guidance.
The challenge editor also groups details, runtime resources and checker controls
under focusable headings that support direct links. The same browser journey checks live
operational locks, the unsaved-change save bar, and the save-before-apply guard in
[CompetitionMaintenancePanel.tsx](../../../../web/src/components/admin/CompetitionMaintenancePanel.tsx).

[web/vite.config.mts](../../../../web/vite.config.mts) configures `vite-plugin-pages` for `web/src/pages/**/*.tsx`.
[web/src/App.tsx](../../../../web/src/App.tsx) imports `~react-pages`, renders `useRoutes`, and composes the
theme, notifications, dialogs, WSRX, guide, viewer identity and SWR providers.
An `Index.tsx` represents its directory, brackets represent parameters, and
[the fallback page](../../../../web/src/pages/%5B...all%5D.tsx) handles unmatched
routes. Sibling `.ts` helpers and CSS files are not pages.

| Browser surface | Source directory | Shared ownership to inspect |
| --- | --- | --- |
| `/`, `/about`, `/donations`, `/posts`, `/guide` | [web/src/pages/](../../../../web/src/pages/) | [web/src/components/WithNavbar.tsx](../../../../web/src/components/WithNavbar.tsx), [web/src/components/PageHeader.tsx](../../../../web/src/components/PageHeader.tsx) |
| `/account/*`, `/teams` | [web/src/pages/account/](../../../../web/src/pages/account/), [web/src/pages/Teams.tsx](../../../../web/src/pages/Teams.tsx) | [web/src/components/AccountView.tsx](../../../../web/src/components/AccountView.tsx), [web/src/hooks/useUser.tsx](../../../../web/src/hooks/useUser.tsx) |
| `/games`, `/challenges` | [web/src/pages/games/](../../../../web/src/pages/games/), [web/src/pages/challenges/](../../../../web/src/pages/challenges/) | [web/src/components/GameCard.tsx](../../../../web/src/components/GameCard.tsx), [web/src/components/ChallengeCard.tsx](../../../../web/src/components/ChallengeCard.tsx) |
| `/games/:id/*` | [web/src/pages/games/[id]/](../../../../web/src/pages/games/%5Bid%5D/) | [web/src/components/WithGameTab.tsx](../../../../web/src/components/WithGameTab.tsx), [web/src/components/WorkspaceBar.tsx](../../../../web/src/components/WorkspaceBar.tsx), [web/src/components/competition/](../../../../web/src/components/competition/) |
| `/games/:id/monitor/*` | [web/src/pages/games/[id]/monitor/](../../../../web/src/pages/games/%5Bid%5D/monitor/) | [web/src/components/WithGameMonitor.tsx](../../../../web/src/components/WithGameMonitor.tsx), [web/src/components/monitor/](../../../../web/src/components/monitor/) |
| `/admin/*` | [web/src/pages/admin/](../../../../web/src/pages/admin/) | [web/src/components/admin/WithAdminTab.tsx](../../../../web/src/components/admin/WithAdminTab.tsx), [web/src/components/admin/](../../../../web/src/components/admin/) |
| `/admin/games/:id/*` | [web/src/pages/admin/games/[id]/](../../../../web/src/pages/admin/games/%5Bid%5D/) | [web/src/hooks/useEdit.ts](../../../../web/src/hooks/useEdit.ts), [web/src/components/WithRole.tsx](../../../../web/src/components/WithRole.tsx) |

List every currently discovered page using the existing visual route catalog:

```sh
node --input-type=module -e 'import {discoverPageRoutes} from "./tests/visual/route-catalog.mjs"; for (const r of discoverPageRoutes({gameId:1,challengeId:1,postId:"example"})) console.log(r.path+"\tweb/src/pages/"+r.sourceFile)'
```

Those IDs are placeholders for discovery, not seeded records. The catalog's
fixture auth classification is not backend permission enforcement. For actual
route matching, follow Vite's configuration and React Router.

## Shared concerns

For private HTTP origins, [UUIDs](../../../../web/src/utils/Uuid.ts) use secure
random bytes and [SHA-256](../../../../web/src/utils/Sha256.ts) preserves request
signatures without SubtleCrypto. See [CSV import](../../../../web/e2e/user-import-review.spec.mjs)
and the [writeup dialog](../../../../web/src/components/WriteupSubmitModal.tsx).
The [upload journey](../../../../web/e2e/writeup-upload.spec.mjs) covers status
reads, lost replies, operation reuse and fresh-context readback at desktop and
compact widths. Pair it with the [PostgreSQL handler regression](../../../../src/controllers/game/writeup_tests.rs)
for the stored bytes, team boundary and single published reference. The
[writeup transaction](../../../../src/services/blob_refs/writeups.rs) distinguishes
an exact retry from a new submission of the same bytes under the stage lock.
Only a new submission queues a scan and records a submission in the audit log.

Worker inventory distinguishes certificate enrollment from platform reports and
connectivity in [workers.tsx](../../../../web/src/pages/admin/workers.tsx).
[The directory browser tests](../../../../web/e2e/admin-directory.spec.mjs) cover
the unenrolled, enrolled-before-first-report and connected states.

The event [monitor toolbar](../../../../web/src/components/monitor/MonitorFeedToolbar.tsx)
is shared by Events and Submissions. [CheatCheck](../../../../web/src/pages/games/%5Bid%5D/monitor/CheatCheck.tsx)
owns the event's in-memory review filters and the handoff from
[team review](../../../../web/src/components/monitor/CheatInfo.tsx) to the
[flag incident log](../../../../web/src/components/monitor/CheatSubmissionLog.tsx).
[reviewQueue.ts](../../../../web/src/components/monitor/reviewQueue.ts) filters the
report and counts matching teams per band. Scoring, source records and access
remain with the [detection owners](cheat-detection-map.md).

[Review sources](../../../../web/src/components/monitor/SuspicionEvidenceReview.tsx)
and [related findings](../../../../web/src/components/monitor/FusedEvidencePanel.tsx)
share [expandable evidence fields](../../../../web/src/components/monitor/EvidenceFields.tsx).
[MonitorRecords](../../../../web/src/components/monitor/MonitorRecords.tsx)
owns filters and pagination for AI chat links and solver uploads.
[Traffic](../../../../web/src/pages/games/%5Bid%5D/monitor/Traffic.tsx)
coordinates the challenge, team and file lists.

[ErrorTelemetry](../../../../web/src/utils/ErrorTelemetry.ts) owns sanitized
browser capture and ephemeral sessions. [ReportProblem](../../../../web/src/components/ReportProblem.tsx)
owns automatic-report feedback and the standalone **Report challenge** form.
It keeps the active text field in view as the viewport resizes.
[ChallengeModal](../../../../web/src/components/ChallengeModal.tsx) keeps the dialog
mounted across layout changes and restores focus after the challenge becomes
interactive again. [ChallengeWorkspace](../../../../web/src/components/competition/ChallengeWorkspace.tsx)
retains unsent reports across reloads in tab storage scoped by viewer, team and event.
The challenge modal also hosts the [team ZIP browser](../../../../web/src/components/competition/AdPatchActivity.tsx)
above the responsive layout so changing width preserves the current search and page.
[Report browser checks](../../../../web/e2e/challenge-report.spec.mjs) cover rotation, reopening and retry.
The [admin inbox](../../../../web/src/pages/admin/errors.tsx)
uses [validated responses](../../../../web/src/utils/ErrorInbox.ts) and an
[occurrence trace](../../../../web/src/components/admin/ErrorTrace.tsx) with
exact-reference lookup and a diagnostic-only copy action.
The [private UI trace plugin](../../../../web/plugins/vite-private-ui-traces.ts)
maps release assets to application modules and enclosing JSX components.
Keep maps and the index outside public assets. Send only bounded coordinates
and the [opaque asset identifier](../../../../web/src/utils/UiTrace.ts).
See the [operator guide](../../../../docs/deploy/error-inbox.md).

Admin Users applies [account role controls](../../../../web/src/utils/AccountRoles.ts).
Admin Users and Teams share [directory search and paging](../../../../web/src/hooks/useAdminDirectory.ts)
and [toolbar controls](../../../../web/src/components/admin/DirectoryControls.tsx).
The Games directory uses the same pager. [TableViewport](../../../../web/src/components/ui/TableViewport.tsx)
owns scroll regions for wide tables, including [scoreboard detail](../../../../web/src/components/ScoreboardItemModal.tsx)
and [submission review](../../../../web/src/pages/admin/games/%5Bid%5D/pending.tsx).
Desktop and mobile standings share [ScoreboardSummary](../../../../web/src/components/ScoreboardSummary.tsx).
The [browser regression](../../../../web/e2e/admin-directory.spec.mjs) covers late responses, clearing, paging, and retry.

Shared presentation primitives (notices, loading, search fields, sections, metrics)
live in [components/ui](../../../../web/src/components/ui/); the usage rules are in
[frontend-quality.md](frontend-quality.md#shared-ui-primitives).

Toolkit SSH mutations are owned by [AdGuideModal.tsx](../../../../web/src/components/AdGuideModal.tsx).
It projects only operation ID/revision onto API requests; local retry metadata stays
in [PlayerCredentialOperations.ts](../../../../web/src/utils/PlayerCredentialOperations.ts).
[toolkit-ssh.mjs](../../../../tests/visual/toolkit-ssh.mjs) covers upload/reload retry,
revoke/generate, strict fields, HTTP cryptography compatibility and modal accessibility.

Page metadata is reset at route transitions and updated by
[usePageTitle.ts](../../../../web/src/hooks/usePageTitle.ts), using the effective
site description and confirmed-public event/post details.
[seo-metadata.mjs](../../../../tests/visual/seo-metadata.mjs) checks previews,
canonical links, Back navigation and private-page noindex in Chromium.

The app-wide `useFavicon` hook in [useConfig.ts](../../../../web/src/hooks/useConfig.ts)
follows the saved platform logo. [branding-favicon.mjs](../../../../tests/visual/branding-favicon.mjs)
checks upload, replacement, reset, unsaved previews and reloads through the settings UI.

For a stale A&D Ops grid, check the metadata, grid and live reads in
[useGame.ts](../../../../web/src/hooks/useGame.ts). [AdOps.tsx](../../../../web/src/pages/admin/games/%5Bid%5D/AdOps.tsx)
keeps the filtered snapshot visible during transient failures and hides it on
access denial. [event-workspace.spec.mjs](../../../../web/e2e/event-workspace.spec.mjs)
covers address publication, interrupted refresh and recovery.
The [service history dialog](../../../../web/src/components/admin/AdServiceHistoryDialog.tsx)
reads [one service at a time](../../../../src/controllers/edit/ad/timeline.rs).
It never adds history requests to the live dashboard polling loop.
[SLA decisions](../../../../web/src/components/admin/AdSlaDecision.tsx)
use a scoped [preview and confirmation](../../../../web/src/utils/AdSlaReview.ts).
Refresh history after a lost response. Never automatically retry a decision.

Live round layout stability is owned by
[CompetitionStatus.tsx](../../../../web/src/components/competition/CompetitionStatus.tsx)
and its CSS module: reserve the epoch/tick cells and keep notices in one persistent
disclosure with bounded expanded content. The first challenge read uses
[ChallengePanelSkeleton.tsx](../../../../web/src/components/competition/ChallengePanelSkeleton.tsx).
For a stuck round status, check `useAdState` in
[useGame.ts](../../../../web/src/hooks/useGame.ts) and its
[completion poller](../../../../web/src/hooks/useCompletionPolling.ts).
The public A&D timer in [AdLikeScoreboard.tsx](../../../../web/src/components/AdLikeScoreboard.tsx)
uses the pause instant in the [scoreboard response](../../../../src/services/ad/scoring/board.rs).
[round-status.spec.mjs](../../../../web/e2e/round-status.spec.mjs) covers pause, resume and read recovery.
[layout-stability.mjs](../../../../tests/visual/layout-stability.mjs) delays reads,
exercises actual polling, and measures toolbar positions from 320px to desktop.
For jumps during route changes, run
[navigation-layout.mjs](../../../../tests/visual/navigation-layout.mjs). It disables
prefetch/cache, delays route assets and API responses, records browser layout-shift
sources and every-frame shell/control positions, and checks Back/Forward. Its
input-inclusive diagnostic catches shifts excluded by normal CLS after a click;
a deliberate browser shift proves the detector is active.
The arena shares the event content width and cached event DTO with the scoreboard.
[ChallengePanel](../../../../web/src/components/ChallengePanel.tsx) sizes the competition
workspace and [ChallengeModal](../../../../web/src/components/ChallengeModal.tsx) selects
the [A&D](../../../../web/src/components/AdChallengePanel.tsx) or
[KoTH](../../../../web/src/components/KothChallengePanel.tsx) panel. Both use
[CompetitionPanelHeader](../../../../web/src/components/competition/CompetitionPanelHeader.tsx)
for check and scoring status and [CompetitionValue](../../../../web/src/components/competition/CompetitionValue.tsx)
for copy and reveal controls. [arenaTheme.css](../../../../web/src/pages/games/%5Bid%5D/arenaTheme.css)
styles Live Arena inside its shadow root.
The A&D panel uses the team's existing state poll for its address and
`snapshotAt`. Compare addresses only for the same service and draft scope.
Hide copy actions on failed refresh or withdrawal. Suppress stale flag and
SSH status controls. Retain the unsent proof only in the same mounted team's
form through transient refresh failures. Keep the last known
address for up to a minute during replacement so a selected ZIP survives.
See [the player journey](../../../../web/e2e/ad-patch-starter.spec.mjs).
For cold loads and popup opening/closing across all discovered routes, run
[full-layout-scan.mjs](../../../../tests/visual/full-layout-scan.mjs). Its report
lists rendered popup families and contract-generated empty reads. Scrollbar
compensation belongs in [App.css](../../../../web/src/styles/App.css): root gutter
reservation must not be counted again by the modal scroll-lock library.
[App.css](../../../../web/src/styles/App.css) also owns scrollbar colors and Mantine
ScrollArea styling. The app and Live Arena shadow root both import
[NativeScrollbars.css](../../../../web/src/styles/NativeScrollbars.css).
Date-time picker viewport bounds belong to the shared defaults in
[ThemeOverride.ts](../../../../web/src/utils/ThemeOverride.ts); the full layout scan
checks that calendars stay inside the screen without shifting the mobile dock.

| Concern | Owning files/directories |
| --- | --- |
| API types, fetcher, generated/manual hooks | [web/src/Api.ts](../../../../web/src/Api.ts), [web/template/](../../../../web/template/), [web/package.json](../../../../web/package.json) |
| Effective deployment config and user | [web/src/hooks/useConfig.ts](../../../../web/src/hooks/useConfig.ts), [web/src/hooks/useUser.tsx](../../../../web/src/hooks/useUser.tsx) |
| SWR retention and weight estimation | [web/src/utils/Cache.ts](../../../../web/src/utils/Cache.ts), [web/src/utils/CacheWeight.ts](../../../../web/src/utils/CacheWeight.ts), [web/src/utils/BoundedCacheMiddleware.ts](../../../../web/src/utils/BoundedCacheMiddleware.ts) |
| Viewer retirement, late responses, route changes | [web/src/utils/ViewerIdentity.tsx](../../../../web/src/utils/ViewerIdentity.tsx), [web/src/utils/AuthState.ts](../../../../web/src/utils/AuthState.ts), [web/src/utils/ProfileRead.ts](../../../../web/src/utils/ProfileRead.ts) |
| Login completion, safe return URL, OAuth failure | [web/src/utils/CompleteSignIn.ts](../../../../web/src/utils/CompleteSignIn.ts), [web/src/utils/AccountNavigation.ts](../../../../web/src/utils/AccountNavigation.ts), [web/src/utils/OAuthFailure.ts](../../../../web/src/utils/OAuthFailure.ts) |
| Live-feed recovery and bounded polling | [web/src/hooks/useRecoveringHub.ts](../../../../web/src/hooks/useRecoveringHub.ts), [web/src/hooks/useChallengePolling.ts](../../../../web/src/hooks/useChallengePolling.ts), [web/src/hooks/useScoreboardLiveRefresh.ts](../../../../web/src/hooks/useScoreboardLiveRefresh.ts) |
| URL/tab/hash ownership and prefetch | [web/src/hooks/useUrlState.ts](../../../../web/src/hooks/useUrlState.ts), [web/src/hooks/useUrlTab.ts](../../../../web/src/hooks/useUrlTab.ts), [web/src/components/RoutePrefetcher.tsx](../../../../web/src/components/RoutePrefetcher.tsx) |
| Shell, desktop/mobile navigation | [web/src/components/AppHeader.tsx](../../../../web/src/components/AppHeader.tsx), [web/src/components/AppNavbar.tsx](../../../../web/src/components/AppNavbar.tsx), [web/src/components/navigation.ts](../../../../web/src/components/navigation.ts), [web/src/components/mobile/](../../../../web/src/components/mobile/) |
| Language menu, dropdowns and selection checks | [LanguageMenu.tsx](../../../../web/src/components/LanguageMenu.tsx), [SelectOptionContent.tsx](../../../../web/src/components/ui/SelectOptionContent.tsx), [App.css](../../../../web/src/styles/App.css), [control-standard.spec.mjs](../../../../web/e2e/control-standard.spec.mjs) |
| Numbered results and compact page jumps | [ResultPagination.tsx](../../../../web/src/components/ui/ResultPagination.tsx), [PaginationState.ts](../../../../web/src/utils/PaginationState.ts), [result-pagination.spec.mjs](../../../../web/e2e/result-pagination.spec.mjs) |
| Calendar, time fields and grouped choices | [ThemeOverride.ts](../../../../web/src/utils/ThemeOverride.ts), [DateTimePicker.css](../../../../web/src/styles/DateTimePicker.css), [ChoiceControls.css](../../../../web/src/styles/ChoiceControls.css), [control-standard.spec.mjs](../../../../web/e2e/control-standard.spec.mjs) |
| Theme, CSS and localization | [web/src/utils/ThemeOverride.ts](../../../../web/src/utils/ThemeOverride.ts), [web/src/styles/](../../../../web/src/styles/), [web/src/locales/](../../../../web/src/locales/), [web/src/utils/I18n.tsx](../../../../web/src/utils/I18n.tsx) |
| Reusable failure and modal behavior | [web/src/components/RequestError.tsx](../../../../web/src/components/RequestError.tsx), [web/src/components/ErrorFallback.tsx](../../../../web/src/components/ErrorFallback.tsx), [web/src/components/AccessibleModal.tsx](../../../../web/src/components/AccessibleModal.tsx) |
| Alerts, dialogs and notifications | [StatusAlert.tsx](../../../../web/src/components/ui/StatusAlert.tsx), [RetryButton.tsx](../../../../web/src/components/ui/RetryButton.tsx), [confirmationProps.ts](../../../../web/src/components/ui/confirmationProps.ts), [Feedback.css](../../../../web/src/styles/Feedback.css), [Dialogs.css](../../../../web/src/styles/Dialogs.css), [Notifications.css](../../../../web/src/styles/Notifications.css) |
| Receipt, copy and optional feedback | [ErrorReportNotice.tsx](../../../../web/src/components/ErrorReportNotice.tsx), [ErrorReference.tsx](../../../../web/src/components/ui/ErrorReference.tsx), [ReportProblem.tsx](../../../../web/src/components/ReportProblem.tsx), [feedback-controls.spec.mjs](../../../../web/e2e/feedback-controls.spec.mjs) |
| Competition notice meaning and next steps | [CompetitionNotice.tsx](../../../../web/src/components/competition/CompetitionNotice.tsx), [FlagDeliveryNotice.tsx](../../../../web/src/components/competition/FlagDeliveryNotice.tsx), [CompetitionStatus.tsx](../../../../web/src/components/competition/CompetitionStatus.tsx) |
| Public globe countries across all modes | [arenaCountries.ts](../../../../web/src/pages/games/%5Bid%5D/arenaCountries.ts), [arenaGlobe.ts](../../../../web/src/pages/games/%5Bid%5D/arenaGlobe.ts) |
| Guidance, Markdown, diagrams and PDF | [web/src/components/guide/](../../../../web/src/components/guide/), [web/src/components/MarkdownRenderer.tsx](../../../../web/src/components/MarkdownRenderer.tsx), [web/src/components/admin/](../../../../web/src/components/admin/) |

The [next-action checks](../../../../web/e2e/next-actions.spec.mjs) cover the event
page's main action, breadcrumbs, empty player pages, the missing-page fallback and
heading levels. [HeadingBaseExtension](../../../../web/src/utils/marked/HeadingBaseExtension.ts)
nests author Markdown under the page title.

Before introducing a library or helper, inspect [web/package.json](../../../../web/package.json) and nearby
usage: Mantine for UI/dialogs, SWR for reads, React Router for navigation, i18next
for languages, SignalR for hubs, DOMPurify/marked for Markdown, react-pdf/pdfjs for
PDF, ECharts for charts, Pixi for the arena, xterm/WSRX for terminals/tunnels.
A dependency's presence alone does not prove it fits a new use case.

[Resource classification](../../../../web/src/utils/BrowserAssets.ts) supplies
closed fields for the browser inbox. For stale chunk reports check the
[retention service](../../../../src/server/frontend_assets.rs) and
[shared storage](../../../../docs/deploy/scaling.md#keeping-browser-tabs-working-during-updates).

## Find the exact caller and check it

```sh
rg -n 'useScoreboardPage|api/game/.*/scoreboard' web/src
rg --files web/src | rg 'Cache|Identity|Scoreboard|Login'
rg -n 'mutate\(|useRecoveringHub|useSWR' web/src/hooks web/src/components
```

Quote bracketed filenames in shell commands. Keep profile/config reads on the
shared provider; verify viewer/game dimensions before reusing a key. Read the
[checks map](checks-map.md) for focused utility tests and the matching browser
suite. Fixture-only browser success does not replace backend permission tests.
