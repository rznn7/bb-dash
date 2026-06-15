# Testing strategy

This is the single source of truth for the **testing-strategy section** of every
`td-design` doc. Each roadmap feature goes through `td-red` → `td-green`, so each
design must say *which layers it tests and how*, referencing this file.

## What tests are for here

bb-dash is a solo TUI with three kinds of side effect: network (Bitbucket API),
git shell-outs, and terminal rendering. Tests exist to **drive design and catch my
own logic/interaction bugs in a tight loop** — not to freeze pixels. So we test
hard where feedback is unambiguous (pure logic, state machines) and lightly where
it isn't (render = panic/smoke net only). We do **not** test real network or real git.

## Layers

| Layer | What we assert | How | Cost | TDD? |
|---|---|---|---|---|
| **Pure logic** | conversions, query/filter string building, config parse, keybind parse | call fn, `assert_eq!` | cheap | Yes — primary |
| **Component state** | `KeyEvent` → state change + `KeyEventResponse`; mode/popup/focus transitions | construct component, inject loaded data, feed events, assert state | low | Yes — primary |
| **Render smoke** | no panic; key substrings present (PR title, "Merge", etc.) | render to ratatui `TestBackend` at 1–2 sizes, scan buffer | low | Sparingly — one per component |
| **Network / git** | — | not tested | — | No |

No golden snapshots. No `insta`, no `mockall`. Std `assert_eq!` + ratatui's
built-in `TestBackend` only. Revisit deps only when a concrete pain appears.

## The seam: inject loaded data, not the network

`BitbucketClient` methods already return **app models** (`PullRequest`, `Account`,
`PaginatedPullRequests`, …), not raw API types. Component logic operates on
already-loaded models held in `ResourceState<T>`. So the test seam is the **model**,
not the HTTP client:

- Build a model literal in the test (e.g. a `PullRequest { … }`).
- Put the component into `ResourceState::Loaded(model)` via a test-only constructor
  or `#[cfg(test)]` setter.
- Drive `handle_event_key` / `render` and assert.

This needs **zero mocking** and covers the vast majority of behavior, because the
interesting logic runs *after* data has loaded.

### Fallback: `BitbucketApi` trait (deferred — introduce only when needed)

If a feature's logic genuinely lives in the fetch wiring (e.g. pagination cursor
advancing across calls), extract a trait and make the component **generic** over it
(`<C: BitbucketApi>`), then hand-roll a fake in tests. Generic — not `dyn` —
because native `async fn` in traits is not `dyn`-safe without boxed futures or an
extra dep, and we're std-only. Do this lazily, per feature, not up front.

## Conventions

- Inline tests: `#[cfg(test)] mod tests { use super::*; … }` at the bottom of the
  file under test (matches `bitbucket_repo.rs`).
- Runner: `cargo test`. Async tests: `#[tokio::test]`.
- Names: `test_<unit>_<condition>_<expected>`, e.g. `test_handle_key_enter_opens_detail`.
- One behavior per test. Arrange / act / assert, no shared mutable fixtures.

## Templates

### Pure logic
```rust
#[test]
fn test_build_query_filters_by_author() {
    let q = build_pr_query(Author::Me, State::Open);
    assert_eq!(q, r#"author.uuid = "{me}" AND state = "OPEN""#);
}
```

### Component state
```rust
#[test]
fn test_enter_opens_detail() {
    let mut tab = MyPullRequestsTab::with_loaded(vec![pr_fixture(1)]);
    let resp = tab.handle_event_key(key(KeyCode::Enter));
    assert!(matches!(resp, KeyEventResponse::Consumed));
    assert!(tab.detail_open());
}
```

### Render smoke
```rust
#[test]
fn test_detail_renders_title_no_panic() {
    let tab = MyPullRequestsTab::with_loaded(vec![pr_fixture(1)]);
    let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
    term.draw(|f| tab.render(f, f.area())).unwrap();
    let dump = buffer_to_string(term.backend().buffer());
    assert!(dump.contains("PR #1"));
}
```

Shared test helpers (`pr_fixture`, `key`, `buffer_to_string`) live in a
`#[cfg(test)]` module or `src/test_support.rs` gated behind `cfg(test)`.

## What we deliberately don't test

- Real HTTP to Bitbucket and the generated client (`bitbucket-client/`).
- Real git commands (`bitbucket_repo.rs` shell-outs) — only the **pure** parsing
  around them (already covered).
- Exact visual layout / styling — smoke tests check presence, not pixels.

## Per-feature design checklist

Every `td-design` testing-strategy section answers:

1. **Pure logic introduced?** → unit tests (always, if any).
2. **New state/interaction?** → component-state tests for each transition.
3. **New component or major render change?** → one render smoke test.
4. **Fetch-wiring logic?** → only then, `BitbucketApi` trait + fake; else inject loaded data.
5. **Anything left to manual verification?** → name it explicitly (it won't be tested).
