# Goals

Activate the **NeedMyReview** tab (currently a "wip" stub) so it shows the open
PRs where I am a requested reviewer, with the same list/detail/checkout/open/copy
experience the MyPullRequests tab already has.

Secondary goal: do it by **generalizing** the existing `MyPullRequestsTabComponent`
into one query-parameterized PR-list component, instantiated twice. This removes
the only thing that was PR-feed-specific (the query string) and lays the
foundation for Phase 4 (custom config-driven sections).

# Non-Goals

- No new **list/detail interaction** — reuse `PrDetailComponent`,
  `CheckoutController`, approval popup, keymap unchanged.
- Not adding comments / merge / decline / approve actions (later Phase 1 items).
- Not adding config-driven sections yet (Phase 4) — just two hard-coded feeds.
- Not changing pagination (still page 1, limit 25).
- Not changing how detail fetchers enrich participants.
- *(Scope note: we **do** touch the shared list widget to add explicit
  loading/empty/error states — see Desired Behavior. This improves the existing
  MyPullRequests tab too, by design.)*

# Desired Behavior

- Switching to the NeedMyReview tab (`l`/Right; `h`/Left back) shows a PR table
  identical in layout to MyPullRequests, listing **open PRs where I am a reviewer**.
- All existing list keys work in this tab: `Enter` (detail), `r` (refresh),
  `Up`/`Down`, `o` (browser), `y` (copy link), `c` (checkout).
- `?` shows per-tab keybindings (no longer empty for NeedMyReview).

**Feed states** (applied to the shared widget — both tabs get them):

- **Loading** → centered `Loading pull requests…` (was a bare `...`; now labeled
  and distinguishable from empty).
- **Empty** (loaded, zero PRs) → centered per-feed message instead of a blank
  pane. Author feed: `No open pull requests.` Reviewer feed:
  `Nothing awaiting your review.` This is the **common** steady state for the
  reviewer feed, so it must read as intentional, not broken.
- **Error** (fetch failed) → centered `Failed to load — press r to retry.` so the
  `r` affordance is surfaced exactly when needed. (Today this state is
  unreachable — see Implementation Details — so this is genuinely new behavior.)
- Row-action keys (`Enter`/`o`/`y`/`c`) are **no-ops when there is no selected
  row** (empty/loading/error) — already the case via `get_selected_pr()` bailing;
  confirm it stays a silent no-op, no panic.

The MyPullRequests tab keeps its keymap and layout; only its empty/loading/error
rendering improves (previously blank / bare `...`).

# Design

Generalize `MyPullRequestsTabComponent` → `PullRequestsTabComponent`, parameterized
by the **query string** it fetches with. App builds the query for each feed via a
pure helper and instantiates the component twice.

- New file: rename `my_pull_requests_tab.rs` → `pull_requests_tab.rs`.
  `MyPullRequestsTabComponent` → `PullRequestsTabComponent`,
  `MyPullRequestsTabWidget` → `PullRequestsTabWidget`.
- The component drops the internal `format!("author.uuid = ...")`. Instead it
  stores a `query: String` passed at construction and uses it in
  `fetch_pull_requests`. (It still needs `user_uuid` to pass into
  `PrDetailComponent`, so keep that field — add a one-line comment that
  `user_uuid` is **detail-view only, not for query building**, so a future
  reader doesn't "fix" the apparent redundancy.)
- Also store an `empty_message: String` (per feed) for the empty-state render.
- Pure query builder lives free in the module:
  ```rust
  enum PrFilter { AuthoredByMe, ReviewerIsMe }
  fn build_pr_query(filter: PrFilter, user_uuid: &str) -> String
  ```
  - `AuthoredByMe`   → `author.uuid = "{uuid}" AND state = "open"`
  - `ReviewerIsMe`   → `reviewers.uuid = "{uuid}" AND state = "open"`
- `App` holds two components: `my_pull_requests_component` and
  `need_my_review_component`, both `PullRequestsTabComponent`.
- `draw`, `handle_key_event`, `?` help, and the run-loop `update()` route to the
  component for `selected_tab` (NeedMyReview no longer special-cased to a stub /
  empty keybindings).

**Feed-state rendering (shared widget).** The widget switches on the component's
state instead of `Some(loaded) | None`:

- `Uninitialized` (not yet viewed — lazy-init) → render nothing or the loading
  line; never reached once a tab has been opened.
- `Loading` → `Loading pull requests…`
- `Loaded` with non-empty `values` → the table (today's behavior).
- `Loaded` with empty `values` → the per-feed `empty_message`.
- `Failed` → `Failed to load — press r to retry.`

**Error plumbing (new).** `ResourceState::Failed` exists but is dead code, and
`Fetcher::try_get` currently swallows the `Err` arm (`.ok().and_then(|r| r.ok())`),
so a failed fetch hangs in `Loading` forever. To make `Failed` reachable:

- Change `Fetcher::try_get` to distinguish *pending* from *resolved-with-result*,
  e.g. return `Option<anyhow::Result<T>>` (`None` = still pending, `Some(Ok)` =
  done, `Some(Err)` = failed). This is a shared signature — update the PR-list and
  detail-fetcher call sites accordingly (detail fetchers may keep ignoring `Err`).
- Component sets `ResourceState::Failed` on `Some(Err)`.

**Fetch timing: lazy-init.** Each tab is fetched the first time it becomes
visible, so we don't fire two feeds' worth of detail fetchers at startup. Model
this as a real, **assertable** state (`Uninitialized` variant or an
`is_initialized()` predicate) — not just an absent fetcher — so a component-state
test can pin the transition. `update()` is a no-op while `Uninitialized`; the
first `draw`/activation triggers `init()` → `Loading`.

## Diagram

```mermaid
flowchart TD
  App[App]
  myPR[PullRequestsTabComponent<br>query = AuthoredByMe]
  needReview[PullRequestsTabComponent<br>query = ReviewerIsMe]
  buildQuery(build_pr_query<br>filter: PrFilter, uuid: &str : String)
  widget[PullRequestsTabWidget]
  detail[PrDetailComponent]
  checkout[CheckoutController]

  App -->|selected_tab routing| myPR
  App -->|selected_tab routing| needReview
  App --> buildQuery
  buildQuery -->|query: String| myPR
  buildQuery -->|query: String| needReview
  myPR --> widget
  needReview --> widget
  myPR --> detail
  myPR --> checkout
  needReview --> detail
  needReview --> checkout
```

## Implementation Details

- **BBQL reviewer field — CONFIRMED via curl** against `rznn/shingshang`:
  `reviewers.uuid = "{uuid}" AND state = "open"` returns HTTP 200, filters
  correctly (author feed → 2 PRs, reviewer feed → 0 PRs on this solo repo, both
  correct). No client-side fallback needed. UUID is brace-wrapped
  (`{d002e025-…}`), already the format `user_uuid` carries.
- Lazy-init: add an `is_initialized`/`ResourceState` check, or only call `init()`
  on tab activation. Keep `update()` a no-op for uninitialized tabs.
- Query string casing: existing code uses `state = "open"` (lowercase) — keep
  identical to avoid behavior drift.
- **Already-satisfied accessibility points (no work, just confirmed):** selected
  row uses `Modifier::REVERSED` (non-color cue ✓, my_pull_requests_tab.rs:437);
  active tab uses `.reversed().bold()` (non-color ✓, tui.rs:101); PR state shows a
  text label (`open`/`merged`/…) not color alone ✓. So focus-visibility and
  color-as-sole-signal concerns are met by inheritance.
- **Help overlay:** keymaps are identical across both tabs, so the per-tab `?`
  list will read the same except the tab name — acceptable. No need to unify into
  one overlay (the existing `HelpPopupComponent` already takes a tab name).
- **Selection/scroll on tab switch:** each tab is its own component instance and
  keeps its own `selected_pr_idx`, so per-tab selection persists across switches
  for free — the desired behavior. No shared cursor.

# Testing Strategy

Per TESTING.md: pure logic + component-state are primary; one render smoke;
no network/git.

## build_pr_query (pure logic) — primary

### Builds author query:
- Act: `build_pr_query(PrFilter::AuthoredByMe, "U123")`.
- Assert: `== r#"author.uuid = "U123" AND state = "open""#`.

### Builds reviewer query:
- Act: `build_pr_query(PrFilter::ReviewerIsMe, "U123")`.
- Assert: `== r#"reviewers.uuid = "U123" AND state = "open""#`.

### Author query equals the pre-refactor literal (regression guard, PR1):
- Pin the produced author query to the exact old `format!` output so the rename
  provably doesn't drift behavior. (XP concern #2.)

## PullRequestsTabComponent (component state)

### Renders loaded PRs (render smoke):
- Arrange: `with_loaded(vec![pr_fixture(1)])`. Act: render to `TestBackend`.
- Assert: buffer contains `#1` and the PR title; no panic.

### Renders each feed state (render smoke, PR2):
- **Loading** → buffer contains `Loading pull requests`.
- **Empty** (`with_loaded(vec![])`, given an `empty_message`) → buffer contains
  that message, not a blank pane.
- **Failed** → buffer contains `Failed to load` and `r`.

### Lazy-init transition is assertable (component state, PR3):
- Fresh component is `Uninitialized`; `update()` leaves it `Uninitialized`
  (no fetch). Act: activate/`init()`. Assert: transitions to `Loading`.
  (XP concern #5 — replaces the eyeball-the-log check.)

### Existing list-key behaviors still pass after rename:
- Current MyPullRequests state tests (Enter opens detail, Up/Down move selection)
  carry over unchanged against the renamed type.

## App-level routing (component state, PR3)

### NeedMyReview tab routes keys to its component:
- Arrange: `App` with NeedMyReview selected and that component `with_loaded`.
- Act: feed `Enter`. Assert: that component opened detail (not MyPullRequests's).
- **Timebox the App test seam first** (XP concern #3): if a cheap test
  constructor for `App` (injected components / fake `user_uuid`) is feasible,
  build it — it pays off for every future tab. Only if genuinely too heavy, drop
  to manual verification *and record it as App-under-seamed tech debt* — do not
  silently drop PR2/PR3's only behavioral guard.

## Left to manual verification
- (Reviewer BBQL query already confirmed working via curl, see Impl Details.)
- Real network failure actually rendering the `Failed` state (we test the state
  transition with an injected `Failed`, not a real socket error).

# PR Plan

```mermaid
flowchart LR
  PR1[PR1: rename + generalize<br>no behavior change] --> PR2[PR2: feed states<br>loading/empty/error<br>shared widget]
  PR2 --> PR3[PR3: activate<br>NeedMyReview feed]
```

- **PR1 — Generalize, no behavior change.** Rename component/widget/file
  (`MyPullRequests*` → `PullRequests*`, `my_pull_requests_tab.rs` →
  `pull_requests_tab.rs`), introduce `PrFilter` + `build_pr_query`, App builds the
  author query via it and passes as `query`. **Enumerate every changed call site**
  in the PR description (App ctor, `mod` decl, imports, widget type, tui.rs
  routing) so the diff audits as mechanical; gate on `git grep MyPullRequests` ==
  0 hits after. MyPullRequests behaves exactly as before — render unchanged. Tests:
  `build_pr_query` units + author-literal regression guard + carried-over state
  tests. *Reviewable as a pure refactor.* (XP #1, #2.)
- **PR2 — Feed states on the shared widget.** Surface fetch errors
  (`Fetcher::try_get` → `Option<Result<T>>`, set `ResourceState::Failed`); render
  `Loading…` / `empty_message` / `Failed` states; add the `empty_message` ctor
  param (MyPullRequests gets `No open pull requests.`). **Improves the existing
  MyPullRequests tab** — no NeedMyReview yet. Tests: per-state render smokes.
  *Independently shippable, visible win on its own.*
- **PR3 — Activate NeedMyReview.** Add the second component instance (reviewer
  query + its `empty_message`), route `draw`/`handle_key_event`/`?`/`update` to
  it, lazy-init with the assertable `Uninitialized`→`Loading` transition. Remove
  the stub. Tests: reviewer-query unit, lazy-init transition, App routing (per
  seam timebox above). *The user-visible NeedMyReview slice.*

# Alternatives Considered

- **Duplicate into NeedMyReviewTabComponent** — rejected: ~500 lines copied, two
  maintenance points, no payoff toward Phase 4.
- **Extract query-builder only, keep two thin structs** — rejected: still
  duplicates list/detail/checkout wiring; less clean than one component.
- **Eager-init both feeds at startup** — rejected (for now): doubles detail
  fetchers (50 PR GETs) before the second tab is ever viewed. Lazy-init instead.

# Kitchen Sink

- ~~Risk: reviewer BBQL field unconfirmed~~ — **resolved**, `reviewers.uuid`
  confirmed valid via curl. No remaining unknowns.
- Future: once Phase 4 lands, both feeds become config-driven sections over the
  same `PullRequestsTabComponent` — this refactor is the seam for that.
- `r` refreshes the **visible tab only** (per-component, current behavior). Decided.

## Deferred from design review (logged as backlog, not this doc)

Security analyst (verdict: approve) raised hardening items not blocking this
feature — track separately:

- **UUID validation at the `build_pr_query` boundary** — interpolation is safe
  today (server-issued brace-wrapped UUID, no quotes), but a `UserUuid` newtype
  or `"`/`\` escaping would make the invariant type-enforced rather than assumed.
- **Confirm `q` is URL-encoded by the client** (`.query(&[("q", …)])`), not
  string-concatenated into the URL.
- **Enforce 0600 on the credential file** (create with mode; refuse/warn if wider).
- **Redact the Basic-auth token** from `Debug`/logs (`RUST_LOG`,
  request-logging, error formatting).

Stale-data-on-revisit (UX #7): revisiting a lazily-inited tab shows cached
results; `r` is the manual refresh. Auto-refresh is Phase 6 (`refetchIntervalMinutes`).
Left as-is for now.

## Design-review outcome

Reviewed by accessibility / security / ux / xp agents. No hard conflicts.
Verdict: **request-changes → resolved.** Folded in: all feed states
(loading/empty/error) on the shared widget, XP nits (author-literal regression
test, assertable lazy-init, `git grep` gate, `user_uuid` comment, App-seam
timebox). Confirmed already-satisfied: non-color focus cues, text PR-state
labels, per-tab selection persistence. Parked: security hardening (backlog above).
