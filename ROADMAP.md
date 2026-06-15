# Roadmap

Goal: match [gh-dash](https://github.com/dlvhdr/gh-dash) feature set for Bitbucket.

Each bullet = one `td-design` → impl flow, kept small. Check off as shipped.

**Current state:** MyPullRequests list + detail, approval popup, checkout (`c`), open in browser (`o`), copy link (`y`), help (`?`). NeedMyReview tab stubbed.

---

## Phase 1 — Finish review workflow

Close the half-built loop. Reuses existing list/detail patterns.

- [ ] Activate **NeedMyReview** tab (reuse MyPRs list widget; query `reviewers.uuid = me`)
- [ ] **View PR comments** in detail view (fetch + render thread)
- [ ] **Add comment** action (editor input)
- [ ] **Merge** PR action (confirm prompt)
- [ ] **Decline** PR action (confirm prompt)

## Phase 2 — Code inspection

- [ ] **Diff view** (fetch PR diff, render in pane)
- [ ] **Diff via external pager** (`delta` / `less` fallback)
- [ ] **Commit list** in detail view

## Phase 3 — Search & scale

- [ ] **Search bar** — live-edit current list query (`/`)
- [ ] **Pagination** / load-more (API `next` exists; UI only loads page 1)

## Phase 4 — Configurable sections (gh-dash core feature)

- [ ] **Config file** load (YAML; XDG path + project-local)
- [ ] **Custom PR sections** from config queries
- [ ] **Section tabs** with result counts
- [ ] **Per-section fetch limit**

## Phase 5 — Customization

- [ ] **Custom keybindings** from config
- [ ] **Theme** config (colors)
- [ ] **Configurable columns** (width / hidden / grow)
- [ ] **Custom shell-command actions** with template vars (`{{.PrNumber}}`, etc.)

## Phase 6 — Automation

- [ ] **Auto-refresh** on interval (`refetchIntervalMinutes`)
- [ ] **Watch CI checks** + desktop notification

---

## Deferred

No clean Bitbucket analog / low value. Revisit if wanted.

- Issues view
- Notifications view
- Mark-ready-for-review (draft toggle)
