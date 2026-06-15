use std::sync::Arc;

use anyhow::{Context, bail};
use arboard::Clipboard;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Cell, Paragraph, Row, Table, Widget},
};
use tracing::error;

use crate::{
    bitbucket_client::BitbucketClient,
    bitbucket_repo::BitbucketRepo,
    components::{
        Component, KeyBinding, KeyEventResponse, checkout_status::CheckoutController,
        pr_detail::PrDetailComponent,
    },
    debug_pretty,
    fetcher::{Fetcher, ResourceState},
    models::{PaginatedPullRequests, ParticipantState, PullRequest, PullRequestState},
};

const LOADING_TEXT: &str = "...";

/// Selects which BBQL feed query [`build_pr_query`] produces.
pub enum PrFilter {
    AuthoredByMe,
    /// Wired into the NeedMyReview feed in PR3; only used by tests until then.
    #[allow(dead_code)]
    ReviewerIsMe,
}

/// Build the BBQL `q` string for a pull-request feed.
pub fn build_pr_query(filter: PrFilter, user_uuid: &str) -> String {
    match filter {
        PrFilter::AuthoredByMe => {
            format!("author.uuid = \"{user_uuid}\" AND state = \"open\"")
        }
        PrFilter::ReviewerIsMe => {
            format!("reviewers.uuid = \"{user_uuid}\" AND state = \"open\"")
        }
    }
}

pub struct PullRequestsTabComponent {
    pull_requests: ResourceState<PaginatedPullRequests>,
    pull_requests_fetcher: Option<Fetcher<PaginatedPullRequests>>,
    pr_details_fetchers: Vec<(usize, Fetcher<PullRequest>)>,
    bitbucket_client: Arc<BitbucketClient>,
    bitbucket_repo: Arc<BitbucketRepo>,
    /// BBQL query this feed fetches with (built by the caller via [`build_pr_query`]).
    query: String,
    /// Detail-view only — passed into `PrDetailComponent`; NOT used for query building.
    user_uuid: String,
    selected_pr_idx: usize,
    clipboard: Option<Clipboard>,
    pr_detail: Option<PrDetailComponent>,
    checkout: CheckoutController,
}

impl PullRequestsTabComponent {
    pub fn new(
        bitbucket_client: Arc<BitbucketClient>,
        bitbucket_repo: Arc<BitbucketRepo>,
        user_uuid: String,
        query: String,
    ) -> Self {
        let checkout = CheckoutController::new(bitbucket_repo.clone());
        Self {
            pull_requests: ResourceState::Loading,
            pull_requests_fetcher: None,
            pr_details_fetchers: Vec::new(),
            bitbucket_client,
            bitbucket_repo,
            query,
            user_uuid,
            selected_pr_idx: 0,
            clipboard: Clipboard::new().ok(),
            pr_detail: None,
            checkout,
        }
    }

    fn checkout_selected_pr(&mut self) {
        let branch = match self.get_selected_pr() {
            Ok(pr) => pr
                .source
                .as_ref()
                .and_then(|e| e.branch.as_ref())
                .map(|b| b.name.clone()),
            Err(e) => {
                error!("could not get selected pr: {e}");
                None
            }
        };
        self.checkout.start(branch.as_deref());
    }

    fn fetch_pull_requests(&mut self) {
        self.pull_requests = ResourceState::Loading;
        self.pr_details_fetchers.clear();
        self.pull_requests_fetcher = {
            let client = self.bitbucket_client.clone();
            let repo = self.bitbucket_repo.clone();
            let q = self.query.clone();
            Some(Fetcher::new(async move {
                client
                    .list_pull_requests(&repo, None, Some(&q), Some(25))
                    .await
            }))
        };
    }

    fn spawn_pr_detail_fetchers(&mut self) {
        let Some(paginated) = self.pull_requests.get() else {
            return;
        };
        let Some(prs) = paginated.values.as_ref() else {
            return;
        };
        self.pr_details_fetchers = prs
            .iter()
            .enumerate()
            .map(|(i, pr)| {
                let client = self.bitbucket_client.clone();
                let repo = self.bitbucket_repo.clone();
                let pr_id = pr.id;
                (
                    i,
                    Fetcher::new(async move { client.get_pull_request(&repo, pr_id).await }),
                )
            })
            .collect();
    }

    fn select_pr_down(&mut self) {
        if let Some(paginated_prs) = self.pull_requests.get()
            && let Some(prs) = paginated_prs.values.as_ref()
            && self.selected_pr_idx < prs.len() - 1
        {
            self.selected_pr_idx += 1;
        }
    }

    fn select_pr_up(&mut self) {
        if self.selected_pr_idx > 0 {
            self.selected_pr_idx -= 1;
        }
    }

    fn copy_pr_link_to_clipboard(&mut self) {
        let href = match self.get_selected_pr() {
            Ok(pr) => pr
                .links
                .as_ref()
                .and_then(|link| link.html.href.as_ref())
                .cloned(),
            Err(e) => {
                error!("could not get selected pr: {e}");
                return;
            }
        };

        let Some(href) = href else {
            error!("PR has no html link");
            return;
        };

        let Some(clipboard) = self.clipboard.as_mut() else {
            error!("clipboard unavailable");
            return;
        };
        if let Err(e) = clipboard.set_text(href) {
            error!("failed to copy pr link to clipboard: {e}");
        }
    }

    fn open_pr_in_browser(&self) {
        if let Err(e) = self
            .get_selected_pr()
            .and_then(|pr| {
                pr.links
                    .as_ref()
                    .and_then(|link| link.html.href.as_ref())
                    .context("PR has no html link")
            })
            .and_then(|href_html| open::that(href_html).context("failed to open browser"))
        {
            error!("could not open selected pr: {e}");
        }
    }

    fn open_pr_detail(&mut self) {
        if let Ok(pr) = self.get_selected_pr() {
            let mut detail = PrDetailComponent::new(
                pr.clone(),
                self.bitbucket_client.clone(),
                self.bitbucket_repo.clone(),
                self.user_uuid.clone(),
            );
            detail.init();
            self.pr_detail = Some(detail);
        }
    }

    fn get_selected_pr(&self) -> anyhow::Result<&PullRequest> {
        if let Some(paginated_prs) = self.pull_requests.get()
            && let Some(prs) = paginated_prs.values.as_ref()
            && let Some(selected_pr) = prs.get(self.selected_pr_idx)
        {
            Ok(selected_pr)
        } else {
            bail!("failed to get selected_pr")
        }
    }
}

impl Component for PullRequestsTabComponent {
    fn init(&mut self) {
        self.fetch_pull_requests();
    }

    fn update(&mut self) {
        if let Some(detail) = self.pr_detail.as_mut() {
            detail.update();
            return;
        }
        self.checkout.poll();
        if let ResourceState::Loading = self.pull_requests
            && let Some(pr_fetcher) = self.pull_requests_fetcher.as_mut()
            && let Some(pr) = pr_fetcher.try_get()
        {
            self.pull_requests = ResourceState::Loaded(pr);
            self.spawn_pr_detail_fetchers();
        }

        // Poll detail fetchers and update participants as they resolve
        if let ResourceState::Loaded(ref mut paginated) = self.pull_requests {
            if let Some(ref mut prs) = paginated.values {
                for (idx, fetcher) in &mut self.pr_details_fetchers {
                    if let Some(detail) = fetcher.try_get() {
                        if let Some(pr) = prs.get_mut(*idx) {
                            pr.participants = detail.participants;
                        }
                    }
                }
            }
        }
    }

    fn handle_event_key(&mut self, key_event: KeyEvent) -> KeyEventResponse {
        if let Some(detail) = self.pr_detail.as_mut() {
            return match detail.handle_event_key(key_event) {
                KeyEventResponse::Consumed => KeyEventResponse::Consumed,
                KeyEventResponse::Ignored => {
                    self.pr_detail = None;
                    KeyEventResponse::Consumed
                }
            };
        }

        if !matches!(key_event.code, KeyCode::Char('c')) {
            self.checkout.dismiss_message();
        }

        match key_event.code {
            KeyCode::Char('r') => {
                self.fetch_pull_requests();
                KeyEventResponse::Consumed
            }
            KeyCode::Down => {
                self.select_pr_down();
                KeyEventResponse::Consumed
            }
            KeyCode::Up => {
                self.select_pr_up();
                KeyEventResponse::Consumed
            }
            KeyCode::Char('o') => {
                self.open_pr_in_browser();
                KeyEventResponse::Consumed
            }
            KeyCode::Char('y') => {
                self.copy_pr_link_to_clipboard();
                KeyEventResponse::Consumed
            }
            KeyCode::Char('c') => {
                self.checkout_selected_pr();
                KeyEventResponse::Consumed
            }
            KeyCode::Enter => {
                self.open_pr_detail();
                KeyEventResponse::Consumed
            }
            _ => KeyEventResponse::Ignored,
        }
    }

    fn keybindings(&self) -> Vec<KeyBinding> {
        if let Some(detail) = &self.pr_detail {
            return detail.keybindings();
        }
        vec![
            KeyBinding {
                key: "Enter",
                description: "View PR details",
            },
            KeyBinding {
                key: "r",
                description: "Refresh pull requests",
            },
            KeyBinding {
                key: "Down",
                description: "Select next PR",
            },
            KeyBinding {
                key: "Up",
                description: "Select previous PR",
            },
            KeyBinding {
                key: "o",
                description: "Open PR in browser",
            },
            KeyBinding {
                key: "y",
                description: "Copy PR link",
            },
            KeyBinding {
                key: "c",
                description: "Checkout PR branch",
            },
        ]
    }

    fn render(&self, frame: &mut Frame, area: Rect) {
        if let Some(detail) = &self.pr_detail {
            detail.render(frame, area);
            return;
        }
        let (table_area, status_area) = if self.checkout.has_message() {
            let [t, s] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
            (t, Some(s))
        } else {
            (area, None)
        };
        let widget = PullRequestsTabWidget {
            pull_requests: self.pull_requests.get(),
            selected_pr_idx: Some(self.selected_pr_idx),
        };
        frame.render_widget(widget, table_area);
        if let Some(s) = status_area {
            let checkout = &self.checkout;
            frame.render_widget(CheckoutStatusLine { checkout }, s);
        }
    }
}

struct CheckoutStatusLine<'a> {
    checkout: &'a CheckoutController,
}

impl Widget for CheckoutStatusLine<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.checkout.render_line(area, buf);
    }
}

pub struct PullRequestsTabWidget<'a> {
    pub pull_requests: Option<&'a PaginatedPullRequests>,
    pub selected_pr_idx: Option<usize>,
}

impl Widget for PullRequestsTabWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if let Some(pull_requests) = self.pull_requests {
            let prs = pull_requests.values.as_deref().unwrap_or(&[]);

            let mut max_id_len = 0usize;
            let mut max_state_len = 0usize;
            let mut max_author_len = 0usize;
            let mut max_approval_len = 0usize;

            let labels: Vec<_> = prs
                .iter()
                .map(|pr| {
                    let id_label = format!("#{}", pr.id);
                    let state_label = pr
                        .state
                        .as_ref()
                        .map_or(String::from("?"), |s| s.to_string().to_ascii_lowercase());
                    let title_label = pr.title.as_ref().map_or(String::from("?"), |t| t.clone());
                    let branch_label = pr
                        .destination
                        .as_ref()
                        .and_then(|d| d.branch.as_ref())
                        .map_or(String::from("?"), |b| b.name.clone());
                    let author_label = pr
                        .author
                        .as_ref()
                        .and_then(|account| account.display_name.as_ref())
                        .map_or(String::from("?"), |display_name| display_name.clone());

                    debug_pretty!(pr);

                    let approved_count = pr
                        .participants
                        .iter()
                        .filter(|p| matches!(p.state, Some(ParticipantState::Approved)))
                        .count();
                    let changes_count = pr
                        .participants
                        .iter()
                        .filter(|p| matches!(p.state, Some(ParticipantState::ChangesRequested)))
                        .count();

                    let approval_label = match (approved_count, changes_count) {
                        (0, 0) => "-".to_string(),
                        (a, 0) => format!("✓{a}"),
                        (0, c) => format!("!{c}"),
                        (a, c) => format!("✓{a} !{c}"),
                    };

                    max_id_len = max_id_len.max(id_label.len());
                    max_state_len = max_state_len.max(state_label.len());
                    max_author_len = max_author_len.max(author_label.len());
                    max_approval_len = max_approval_len.max(approval_label.len());

                    (
                        id_label,
                        state_label,
                        title_label,
                        branch_label,
                        author_label,
                        approval_label,
                        approved_count,
                        changes_count,
                        &pr.state,
                    )
                })
                .collect();

            let rows: Vec<_> = labels
                .iter()
                .enumerate()
                .map(
                    |(
                        i,
                        (
                            id_label,
                            state_label,
                            title_label,
                            branch_label,
                            author_label,
                            _approval_label,
                            approved_count,
                            changes_count,
                            state,
                        ),
                    )| {
                        let row_style = if self.selected_pr_idx == Some(i) {
                            Style::new().add_modifier(Modifier::REVERSED)
                        } else {
                            Style::default()
                        };

                        let state_label_style = match state {
                            Some(PullRequestState::Open) => Style::new().fg(Color::Blue),
                            Some(PullRequestState::Merged) => Style::new().fg(Color::Green),
                            Some(PullRequestState::Declined) => Style::new().fg(Color::Red),
                            Some(PullRequestState::Superseded) => Style::new().fg(Color::Gray),
                            _ => Style::default(),
                        }
                        .add_modifier(Modifier::DIM);

                        let approval_cell = match (*approved_count, *changes_count) {
                            (0, 0) => Cell::from(
                                Span::from("-").style(Style::new().add_modifier(Modifier::DIM)),
                            ),
                            (a, 0) => Cell::from(Span::styled(
                                format!("✓{a}"),
                                Style::new().fg(Color::Green),
                            )),
                            (0, c) => Cell::from(Span::styled(
                                format!("!{c}"),
                                Style::new().fg(Color::Yellow),
                            )),
                            (a, c) => Cell::from(Line::from(vec![
                                Span::styled(format!("✓{a}"), Style::new().fg(Color::Green)),
                                Span::raw(" "),
                                Span::styled(format!("!{c}"), Style::new().fg(Color::Yellow)),
                            ])),
                        };

                        Row::new(vec![
                            Cell::from(
                                Span::from(id_label.as_str())
                                    .style(Style::new().add_modifier(Modifier::DIM)),
                            ),
                            Cell::from(Span::from(author_label.as_str())),
                            Cell::from(Span::from(state_label.as_str()).style(state_label_style)),
                            approval_cell,
                            Cell::from(Line::from(vec![
                                Span::from(title_label.as_str()),
                                Span::from(format!("  {branch_label}"))
                                    .style(Style::new().add_modifier(Modifier::DIM)),
                            ])),
                        ])
                        .style(row_style)
                    },
                )
                .collect();

            let widths = [
                Constraint::Length(max_id_len as u16),
                Constraint::Length(max_author_len as u16),
                Constraint::Length(max_state_len as u16),
                Constraint::Length(max_approval_len as u16),
                Constraint::Fill(1),
            ];
            Table::new(rows, widths).column_spacing(1).render(area, buf);
        } else {
            Paragraph::new(LOADING_TEXT).render(area, buf);
        }
    }
}

// 🚧 work in progress — scaffolded todo tests from
// design-docs/001-activate-need-my-review-tab.md. Bodies are the design's
// arrange/act/assert steps as comments; each is activated one at a time via
// td-red / td-green. Kept `#[ignore]` so they neither run nor block the build.
#[cfg(test)]
mod tests {
    use super::*;

    impl PullRequestsTabComponent {
        /// Construct a component already in `Loaded` state with the given PRs,
        /// bypassing the network and the system clipboard (test seam).
        fn with_loaded(prs: Vec<PullRequest>) -> Self {
            let bitbucket_repo = Arc::new(BitbucketRepo::for_test());
            let checkout = CheckoutController::new(bitbucket_repo.clone());
            Self {
                pull_requests: ResourceState::Loaded(PaginatedPullRequests::from_values(prs)),
                pull_requests_fetcher: None,
                pr_details_fetchers: Vec::new(),
                bitbucket_client: Arc::new(BitbucketClient::new(String::new(), String::new())),
                bitbucket_repo,
                query: String::new(),
                user_uuid: String::new(),
                selected_pr_idx: 0,
                clipboard: None,
                pr_detail: None,
                checkout,
            }
        }

        fn detail_open(&self) -> bool {
            self.pr_detail.is_some()
        }

        fn selected_idx(&self) -> usize {
            self.selected_pr_idx
        }
    }

    fn pr_fixture(id: i32) -> PullRequest {
        PullRequest {
            r#type: String::from("pullrequest"),
            id,
            title: Some(format!("PR {id}")),
            summary: None,
            state: None,
            author: None,
            source: None,
            destination: None,
            merge_commit: None,
            links: None,
            participants: Vec::new(),
            created_on: None,
            updated_on: None,
        }
    }

    // --- build_pr_query (pure logic) — PR1 ---

    #[test]
    fn test_build_pr_query_authored_by_me_builds_author_query() {
        let q = build_pr_query(PrFilter::AuthoredByMe, "U123");
        assert_eq!(q, r#"author.uuid = "U123" AND state = "open""#);
    }

    #[test]
    fn test_build_pr_query_reviewer_is_me_builds_reviewer_query() {
        let q = build_pr_query(PrFilter::ReviewerIsMe, "U123");
        assert_eq!(q, r#"reviewers.uuid = "U123" AND state = "open""#);
    }

    // Note: the literal-regression guard (XP #2) is already covered by
    // test_build_pr_query_authored_by_me_builds_author_query above — it pins the
    // exact pre-refactor `author.uuid = "..." AND state = "open"` string, and the
    // App passes precisely that via build_pr_query(AuthoredByMe, uuid).

    // --- PullRequestsTabComponent feed-state render smokes — PR2 ---

    #[test]
    #[ignore = "todo"]
    fn test_render_loaded_prs_shows_id_and_title() {
        // Arrange: with_loaded(vec![pr_fixture(1)]).
        // Act: render to TestBackend.
        // Assert: buffer contains "#1" and the PR title; no panic.
    }

    #[test]
    #[ignore = "todo"]
    fn test_render_loading_shows_loading_message() {
        // Arrange: component in Loading state.
        // Act: render to TestBackend.
        // Assert: buffer contains "Loading pull requests".
    }

    #[test]
    #[ignore = "todo"]
    fn test_render_empty_shows_empty_message() {
        // Arrange: with_loaded(vec![]) given an empty_message.
        // Act: render to TestBackend.
        // Assert: buffer contains that message, not a blank pane.
    }

    #[test]
    #[ignore = "todo"]
    fn test_render_failed_shows_error_and_retry_hint() {
        // Arrange: component in Failed state.
        // Act: render to TestBackend.
        // Assert: buffer contains "Failed to load" and "r".
    }

    // --- Lazy-init transition (component state) — PR3 ---

    #[test]
    #[ignore = "todo"]
    fn test_uninitialized_update_does_not_fetch() {
        // Arrange: fresh component is Uninitialized.
        // Act: update().
        // Assert: still Uninitialized (no fetch spawned).
    }

    #[test]
    #[ignore = "todo"]
    fn test_init_transitions_uninitialized_to_loading() {
        // Arrange: fresh Uninitialized component.
        // Act: activate / init().
        // Assert: transitions to Loading.
    }

    // --- Carried-over list-key behaviors after rename — PR1 ---

    // Enter -> open_pr_detail -> PrDetailComponent::init() spawns fetchers, so
    // this needs a tokio runtime.
    #[tokio::test]
    async fn test_enter_opens_detail_after_rename() {
        let mut tab = PullRequestsTabComponent::with_loaded(vec![pr_fixture(1)]);
        assert!(!tab.detail_open());
        let resp = tab.handle_event_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(resp, KeyEventResponse::Consumed));
        assert!(tab.detail_open());
    }

    #[test]
    fn test_up_down_move_selection_after_rename() {
        let mut tab = PullRequestsTabComponent::with_loaded(vec![pr_fixture(1), pr_fixture(2)]);
        assert_eq!(tab.selected_idx(), 0);
        tab.handle_event_key(KeyEvent::from(KeyCode::Down));
        assert_eq!(tab.selected_idx(), 1);
        tab.handle_event_key(KeyEvent::from(KeyCode::Up));
        assert_eq!(tab.selected_idx(), 0);
    }

    // --- App-level routing (component state) — PR3, pending seam timebox ---

    #[test]
    #[ignore = "todo"]
    fn test_need_my_review_tab_routes_keys_to_its_component() {
        // Timebox the App test seam first (XP #3). If cheap:
        // Arrange: App with NeedMyReview selected, that component with_loaded.
        // Act: feed Enter.
        // Assert: that component opened detail (not MyPullRequests's).
        // Else: drop to manual verification, record App-under-seamed tech debt.
    }
}
