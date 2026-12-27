# UI/UX standard

This page is the **source of truth for RSCTF interface design** across player,
organizer and administrator screens. Apply it to new work and to the controls
you change. Existing screens may still differ. Update this page when a design
decision changes and link to it from implementation guides.

## Visual direction

**Competition console** means players can recognize a challenge by category,
find their next action and read scores quickly. Organizers can see the effect
of an edit before saving.

- Keep the RS mark, navy and slate surfaces in dark mode, and cool grays and
  white panels in light mode. Separate tasks with spacing and thin borders.
  Reserve shadows for overlays. Group related fields in one panel.
- Keep the classic challenge cards. Put the category icon beside the title,
  then a tinted divider, category, mode and status. Keep the faint category
  watermark behind the content. Align points and solve counts along the bottom
  for Jeopardy. Show live scoring information for continuous modes.
- Give a featured event its poster or a single theme-aware illustration.
  Keep tables, filters and dense lists free of decorative artwork.

These design examples show the same controls with two different event accents.
The player and organizer panels are separate tasks. The scores are sample data.

![Dark example with teal controls, blue Web and violet Crypto cards, and a 30% minimum worth 150 points](./images/controls-dark.png)

![Light example with a violet accent and the same category icons, scoring controls and action hierarchy](./images/controls-light.png)

## Color and typography

### Intuitive coloring

Choose a color by what the action does. Use the same meaning across player,
organizer and administrator screens, even when the event accent is red.

| Meaning | Shared treatment | Examples |
| --- | --- | --- |
| Positive | Teal for starting, continuing or approving | **Create instance**, **Extend**, **Approve** |
| Destructive or negative | Subtle red with an explicit verb. Reserve a solid red button for the final destructive confirmation. | **Destroy**, **Stop**, **Reject** |
| Warning | Amber or orange with a short explanation of the risk | **Expires soon**, **Unsaved changes** |
| Failure | Red message with a recovery step. Keep the recovery action neutral. | **Connection failed** beside **Retry** |
| Neutral | Muted text and surfaces. Show the selected mode with a visible marker. | **Copy**, **Refresh**, **Open**, **Local WSRX** and **WSS URL** |
| General primary action or navigation | Event accent for ordinary primary actions, selection and focus | **Save changes**, **Next**, active tabs |

If the event accent makes a routine action look destructive beside a danger
button, give the routine action a neutral border instead.

In **Instance Info**, give **Extend** a filled positive button with a clock-plus
icon. Give **Destroy** a subtle danger button with a trash icon. Keep both
labels visible. If the instance is expiring, put the warning on the timer.
The action that adds time stays positive.

Define colors once in the theme. Components consume semantic tokens for
actions, surfaces, text, borders, focus and status. Let the active light or
dark scheme determine the shade and contrast. Keep category colors recognizable
when the accent changes. Avoid hardcoded colors in individual components.
Pair status colors with text or a recognizable icon.

### Typography and sizing

| Element | Standard |
| --- | --- |
| Titles | Lexend with a sans-serif fallback. Page 28–40 px, section 20–24 px, card 17–18 px. |
| Labels and body | System sans-serif at 14–16 px. Use 12–13 px for supporting details and 16 px for editable text on small touch screens. |
| Scores, IDs and timers | JetBrains Mono with a monospace fallback. Use tabular numbers and reserve room for changing values. |
| Spacing | Use a 4 px grid. Allow 8 px between related controls, 12–16 px within groups, 16–24 px inside panels and 24–32 px between sections. |
| Corners | 7 px for small elements, 10 px for controls and challenge cards, 14 px for panels. Use fully rounded shapes for switches and small indicators. |
| Controls | Align desktop rows at 40 px, or 36 px in dense toolbars. On touch screens provide at least 44 × 44 px per target, including clear buttons. An icon can stay 16–20 px inside that area. |
| Motion | Use 120–150 ms for control changes and up to 180 ms for panel entry. Respect reduced motion. Keep layout and focus stable during transitions. |

Choose density by task and input method. Map these values to shared theme
tokens and named sizes. A compact visual treatment still needs a full touch
target without overlapping neighboring controls.

## Interaction standards

### Actions and feedback

- Give each task at most one filled primary action. Use a bordered button for
  secondary actions and a subtle button for lower-priority actions. Give every
  icon button an accessible name. Add a tooltip for unfamiliar icons and
  visible text for high-impact actions.
- On an event page, lead with the player's next step: join, open challenges,
  then the final scoreboard. Show approval as a status badge and keep the
  main action above the fold on phones. In an empty state, offer the next
  step there and leave the duplicate out of the page header.
- Show hover, keyboard focus, pressed, disabled and pending states where
  applicable. Explain a blocked action near the control. While saving, prevent
  repeat submissions, preserve button width and announce the outcome.
- Distinguish loading, empty, failure and success. Match skeletons to the
  loaded layout. Explain how to recover, offer retry when safe and preserve
  the user's input after a failure. Put validation messages by the field.
- Put retry beside the message when there is room and below it in a narrow
  panel. Keep dismiss buttons reachable, including on touch screens. A
  notification must never cover a dialog it opens.
- Show the full, selectable error reference and a named copy button. Keep
  optional feedback attached to the displayed reference while editing. After
  submission, announce the result and move focus to the confirmation.
- Name the action in a confirmation dialog. For destructive actions, start
  focus on Cancel. Escape should close the dialog and return focus to the
  opener. Let translated headings and actions wrap before they clip.
- Keep field borders 1 px wide. On hover, increase contrast slightly. A
  click or tap gives the field an accent border and a subtle halo. Keyboard
  navigation uses a 2 px focus ring with 2 px of space around the control.
  Draw one ring around a composite field and keep its buttons independently
  focusable. Preserve error styling and focus indicators in forced colors.

### Search, filters and navigation

- Give search a visible label and a short hint. Reserve space for **Clear**.
  When the field contains text, Escape or Clear removes the query, keeps
  other filters and returns focus to the field. When empty, let the parent
  dialog handle Escape.
- Filter local lists immediately. Keep the Events catalog's 300 ms delay.
  Directory searches that require submission must work with Enter and a
  labeled submit control. Reset pagination when the query changes, announce
  the result count and offer **Reset filters** when nothing matches.
- Use a labeled switch for one independent on/off setting, checkboxes for
  multiple selections and a segmented control for mutually exclusive views.
  Make the entire switch label clickable. Distinguish immediate filters from
  changes that require saving.
- For a short list of mutually exclusive form options, group the choices
  under one visible label. Reserve space for the check mark. Show dependent
  fields below the choices so keyboard focus stays in place.
- Keep result navigation on one line. Use **ResultPagination** for numbered
  results. In narrow panels, show the current and total pages between the
  arrows. Select the count to jump to a page, press Enter to apply or
  Escape to cancel. Announce the new page once.
- In calendars, distinguish today from the selected date. Name the time
  fields and confirmation button. Clearing a date must show the empty
  value and return focus to the field.
- In a dropdown, mark each saved choice with a check and the event accent.
  Keep keyboard focus distinct so moving through options leaves the saved
  choice clear. Use 44 px targets on touch screens and scroll long lists
  inside the menu.
- Keep a searchable dropdown open when nothing matches and explain why the
  list is empty. Make **Clear selection** reachable by keyboard and return
  focus to its field after clearing.
- Open the player challenge filters in a dialog on phones and touch-first
  devices. On larger screens with a mouse, anchor the panel to **Filters**
  and let option lists extend past its edges.
- Show the active tab with a visible marker as well as color. Align numeric
  columns and retain row identity on small screens. Keep keyboard focus and
  the last reachable item clear of the mobile dock.

### Tables, summaries and empty results

- Keep wide tables inside a named, keyboard-focusable scroll region. Use
  **TableViewport** and show scrollbars when content overflows. Keep the
  header and focus ring visible without covering cell actions.
- Use rounded scrollbar thumbs with a muted tint from the active accent.
  Keep the track clear at rest. Emphasize the thumb on hover, keyboard
  focus and drag without changing the scroll region's size. Keep native
  scrollbars on devices without hover and system colors in high contrast mode.
- In narrow review queues, show the record title, status and actions together.
  Reuse the same action labels and permissions as the desktop table.
- Use **Metric** for values with short labels. Pair solve progress with the
  solved count and the total. When leaving a member breakdown, return focus
  to the member or solve row that opened it.
- Distinguish an empty directory from a search with no matches. Offer
  **Clear search** for an applied query and return focus to the field.
  If a page fails to load, keep navigation and retry available. Actions must
  refer only to records from the requested page.

### Event monitoring

- Keep **Events**, **Submissions** and **Cheat Detection** easy to find.
  Use the same search, reset and page controls for both live feeds. Spell
  out submission results so an organizer can identify the relevant filter.
- Keep report freshness and any evaluation failures visible. Group detector
  coverage in a disclosure. Show evidence categories with matching counts
  in tabs on wide screens and one menu when space is limited.
- In team review, show the team, latest matching signal and time, risk band,
  score and participation status together. Keep the review action separate
  from participation changes. Show the team name before confirming a change.
- Treat signals as prompts for review. Keep context separate from scored
  evidence and let reviewers inspect source records before taking action.
  Use the selected participation to find flag incidents on either side of
  a submission. Show how many records are loaded and keep older pages reachable.
- Keep review searches and team selections in the current event workspace.
  Leave participant details out of links. On phones, put extra filters behind
  **Filters** and keep active selections visible when the controls are closed.
- Offer **Review** from network and solve records only when the team ID
  matches one entry in the current report. Keep the list filters intact
  when the reviewer returns. Never infer a match from a display name.
- In team review, let organizers switch between all, scored and unscored
  events. Keep **Related findings** separate and preserve an unfinished
  review while switching tabs. Let long evidence values expand in place.
- Keep record labels, timestamps and actions readable at phone widths.
  On a failed read, keep available rows visible and offer **Retry** beside
  the failure. Show bulk file actions only for a populated selection.

### Administrator control over challenges

Administrators must have full control over each challenge they manage, including
after scoring starts. See the
[organizer guide](../organizers/challenges#control-scoring-and-challenge-type) for the workflow.

Group these actions in the challenge editor, separate from service resets and
event-wide operations.

| Action | Required behavior |
| --- | --- |
| **Reset scoring** | Save a dated snapshot, then reset every team's points for this challenge to zero. Keep submissions, solves and round evidence for review. |
| **Restore scoring** | Let the admin choose a snapshot from this challenge and preview the points each team would recover or lose. Show any results recorded since the snapshot and preserve them in history. |
| **Resume live scoring** | Show the result of counting all eligible evidence again, including play during a hold. |
| **Change challenge type** | Show the current and proposed types side by side. Validate the new settings and explain which scores, attachments, flags, checkers and running services would be affected. Never reset scores implicitly. |

Before confirmation, name the event and challenge and preview changes to team
totals and rankings. Leave other challenges' results intact. If live play
requires a pause or maintenance window, explain why and show how to start it.
Require server authorization, reject stale previews and record who confirmed
each change, when and why.

### A&D and KoTH challenges

- Keep the category and mode visible when a challenge opens. Mark the
  selected card and give live controls room beside the challenge list.
  On small screens, let the description and controls scroll together.
- Show the latest service or hill check beside its scoring multiplier.
  Show the confirmed holder separately from a pending claim. Pair cycle
  progress with the tick count and reset timing when available.
- Mask flags and hill tokens by default. Let players copy a value without
  revealing it and hide it again when the value changes.
- Keep the challenge attachment distinct from the service starter ZIP.
  Place edit restrictions next to the patch controls and keep historical
  edits separate from current service actions.
- In Live Arena, separate event metrics from spectator controls. Keep
  search visible and show filters only when there are choices.

### Sliders and numeric inputs

Keep the label, unit, current value and outcome visible. Provide exact numeric
entry alongside the slider. Synchronize both inputs, label the limits and
support arrow keys, Home and End. Describe invalid values beside the input.

For example, a minimum score of 30% on a 500-point challenge yields **150 pts**.
Use the scoring rule and rounding behavior for the selected challenge.
Adjusting the value updates the draft. **Reset** restores the default,
**Cancel** restores the last saved value and **Save changes** commits the edit.

For chart zoom, show the selected interval, provide keyboard controls and
offer a way to reset the view.

## Implementation and review

Build controls with Mantine and the shared primitives in
`web/src/components/ui/`. Extend the existing button scale and `SearchInput`
before adding variants. Put shared theme decisions in
`web/src/utils/ThemeOverride.ts` and `web/src/styles/App.css`. Compose
repeated patterns in shared components. Pages own layout and task flow.

Use this checklist when reviewing a change.

1. **Accessibility.** Meet WCAG 2.1 AA. Check contrast of at least 4.5:1 for
   ordinary text and 3:1 for large text, essential control boundaries and
   focus indicators. Check pointer and keyboard focus separately. Verify
   light and dark modes with the default accent and a custom accent. Include
   a red accent when reviewing controls alongside destructive actions.
   Check that opposite actions remain distinguishable without color, including
   on hover and keyboard focus.
2. **Keyboard and screen readers.** Check names, reading order, Tab,
   Shift+Tab, Enter, Space, Escape and arrow keys as applicable. Verify
   focus trapping and return, status announcements and error associations.
   Use semantic landmarks, one visible `h1` and sequential headings. Give
   dialogs a programmatic title, lock background scrolling and keep page
   landmarks out of dialogs. Label keyboard-scrollable regions. Hide decorative
   icons from assistive technology and give informative images concise alt text.
   Test reduced motion and a screen reader alongside Axe.
3. **Responsive layout.** Check 320 × 568, 390 × 844, tablet, desktop and
   wide screens. Test zoom, long translations and the on-screen keyboard.
   Avoid clipped labels and horizontal page scroll. On the compact challenge
   list, keep the first challenge visible above the dock.
4. **Regression evidence.** Compare before and after screenshots using
   matching data and viewports. Exercise keyboard and touch interactions,
   loading, empty, disabled, error, retry and saved states. For shared controls,
   check representative player and administrator screens. Preserve access
   rules, scoring, submission behavior and request limits.

See [Source development](./source-development) for local setup and
[Testing and coverage](./testing) for verification.
