use crate::components::account_connected::AccountConnectedComponent;
use crate::components::app_title::AppTitleComponent;
use crate::components::current_repo::CurrentRepoComponent;
use crate::components::help_popup::HelpPopupComponent;
use crate::components::pull_requests_tab::{
    PrFilter, PullRequestsTabComponent, build_pr_query,
};
use crate::components::{Component, KeyBinding, KeyEventResponse};
use crate::models::Account;
use crate::{bitbucket_client::BitbucketClient, bitbucket_repo::BitbucketRepo};
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent};
use futures::StreamExt;
use ratatui::{
    DefaultTerminal, Frame,
    layout::{
        Constraint::{Fill, Length, Max, Min},
        Layout,
    },
    style::{Color, Style},
    widgets::{Paragraph, Tabs},
};
use std::sync::Arc;
use std::time::Duration;
use strum::{Display, EnumIter, FromRepr, IntoEnumIterator};
use tracing::info;

#[allow(dead_code)]
pub struct App {
    is_running: bool,
    accent_color: Color,
    event_stream: EventStream,
    selected_tab: SelectedTab,
    bitbucket_repo: Arc<BitbucketRepo>,
    bitbucket_client: Arc<BitbucketClient>,
    app_title_component: AppTitleComponent,
    account_component: AccountConnectedComponent,
    current_repo_component: CurrentRepoComponent,
    my_pull_requests_component: PullRequestsTabComponent,
    help_popup: Option<HelpPopupComponent>,
}

impl App {
    pub fn new(
        bitbucket_client: Arc<BitbucketClient>,
        bitbucket_repo: Arc<BitbucketRepo>,
        account: Account,
        accent_color: Color,
    ) -> Self {
        let user_uuid = account.uuid.clone().unwrap_or_default();
        Self {
            is_running: false,
            accent_color,
            event_stream: EventStream::default(),
            selected_tab: SelectedTab::default(),
            app_title_component: AppTitleComponent::new(accent_color),
            account_component: AccountConnectedComponent::new(account),
            current_repo_component: CurrentRepoComponent::new(bitbucket_repo.clone()),
            my_pull_requests_component: PullRequestsTabComponent::new(
                bitbucket_client.clone(),
                bitbucket_repo.clone(),
                user_uuid.clone(),
                build_pr_query(PrFilter::AuthoredByMe, &user_uuid),
            ),
            bitbucket_repo,
            bitbucket_client,
            help_popup: None,
        }
    }

    pub async fn run(mut self, mut terminal: DefaultTerminal) -> Result<(), anyhow::Error> {
        info!("start running");
        let mut interval = get_app_interval();
        self.current_repo_component.init();
        self.my_pull_requests_component.init();

        self.is_running = true;
        while self.is_running {
            self.my_pull_requests_component.update();

            tokio::select! {
                _ = interval.tick() => {terminal.draw(|frame| self.draw(frame))?;},
                next_event = self.event_stream.next() => {
                    if let Some(Ok(Event::Key(key_event))) = next_event {
                        self.handle_key_event(key_event)
                    }
                },

            }
        }
        info!("stop running");
        Ok(())
    }

    fn draw(&mut self, frame: &mut Frame) {
        let [header, main_area, footer] =
            Layout::vertical([Length(2), Min(0), Length(1)]).areas(frame.area());
        let tab_titles: Vec<String> = SelectedTab::iter()
            .map(|tab| format!(" {} ", tab))
            .collect();
        frame.render_widget(
            Tabs::new(tab_titles)
                .select(self.selected_tab as usize)
                .highlight_style(Style::default().reversed().bold()),
            header,
        );
        match self.selected_tab {
            SelectedTab::MyPullRequests => {
                self.my_pull_requests_component.render(frame, main_area);
            }
            SelectedTab::NeedMyReview => {
                frame.render_widget(Paragraph::new("NeedMyReview tab - wip"), main_area);
            }
        }

        let [app_title, user_name, repo_slug] = Layout::horizontal([
            Max(self.app_title_component.size()),
            Max(self.account_component.size()),
            Fill(1),
        ])
        .areas(footer);
        self.app_title_component.render(frame, app_title);
        self.account_component.render(frame, user_name);
        self.current_repo_component.render(frame, repo_slug);

        if let Some(help_popup) = &self.help_popup {
            help_popup.render(frame, frame.area());
        }
    }

    fn handle_key_event(&mut self, key_event: KeyEvent) {
        if let Some(help_popup) = &mut self.help_popup {
            match help_popup.handle_event_key(key_event) {
                KeyEventResponse::Consumed => return,
                KeyEventResponse::Ignored => {
                    self.help_popup = None;
                    return;
                }
            }
        }

        if key_event.code == KeyCode::Char('?') {
            let tab_keybindings = match self.selected_tab {
                SelectedTab::MyPullRequests => self.my_pull_requests_component.keybindings(),
                SelectedTab::NeedMyReview => vec![],
            };
            let tab_name = format!("{}", self.selected_tab);
            self.help_popup = Some(HelpPopupComponent::new(
                Self::global_keybindings(),
                tab_keybindings,
                tab_name,
            ));
            return;
        }

        let key_event_response = match self.selected_tab {
            SelectedTab::MyPullRequests => {
                self.my_pull_requests_component.handle_event_key(key_event)
            }
            SelectedTab::NeedMyReview => KeyEventResponse::Ignored,
        };

        if let KeyEventResponse::Ignored = key_event_response {
            self.handle_global_key_event(key_event);
        }
    }

    fn handle_global_key_event(&mut self, key_event: KeyEvent) {
        match key_event.code {
            KeyCode::Char('q') => self.quit(),
            KeyCode::Char('l') | KeyCode::Right => self.next_tab(),
            KeyCode::Char('h') | KeyCode::Left => self.previous_tab(),
            _ => (),
        }
    }

    pub fn next_tab(&mut self) {
        self.selected_tab = self.selected_tab.next();
    }

    pub fn previous_tab(&mut self) {
        self.selected_tab = self.selected_tab.previous();
    }

    fn global_keybindings() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "?",
                description: "Toggle help",
            },
            KeyBinding {
                key: "q",
                description: "Quit",
            },
            KeyBinding {
                key: "h / Left",
                description: "Previous tab",
            },
            KeyBinding {
                key: "l / Right",
                description: "Next tab",
            },
        ]
    }

    fn quit(&mut self) {
        self.is_running = false;
    }
}

const FRAMES_PER_SECOND: f32 = 20.0;

fn get_app_interval() -> tokio::time::Interval {
    let period = Duration::from_secs_f32(1.0 / FRAMES_PER_SECOND);
    tokio::time::interval(period)
}

#[derive(Default, Clone, Copy, Display, FromRepr, EnumIter)]
enum SelectedTab {
    #[default]
    #[strum(to_string = "MyPullRequests")]
    MyPullRequests,
    #[strum(to_string = "NeedMyReview")]
    NeedMyReview,
}

impl SelectedTab {
    fn previous(self) -> Self {
        let current_index = self as usize;
        let previous_index = current_index.saturating_sub(1);
        Self::from_repr(previous_index).unwrap_or(self)
    }

    fn next(self) -> Self {
        let current_index = self as usize;
        let next_index = current_index.saturating_add(1);
        Self::from_repr(next_index).unwrap_or(self)
    }
}
