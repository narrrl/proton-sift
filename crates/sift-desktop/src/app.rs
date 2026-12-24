use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iced::widget::{
    Column, Row, Space, button, center, column, container, mouse_area, pin, progress_bar,
    responsive, row, scrollable, stack, text, text_input,
};
use iced::{Alignment, Element, Length, Subscription, Task, Theme, keyboard, mouse, window};
use proton_auth_rs::browser_captcha;
use proton_auth_rs::device_auth::{self, AuthError};
use proton_auth_rs::{Chunked, KeyringStore, MemoryStore, SecretStore};
use sift_core::{
    Chunk, DuplicatesPage, Id, Index, Overview, RootKind, Tile, TrashPage, count, human_bytes,
    incomplete,
};
use sift_drive::{Engine, Error, Progress, SignIn, Status};
use tokio::runtime::Handle;
use zeroize::Zeroize as _;

use crate::design;
use crate::manage::{self, Manage};

/// The name of this app's entries in the credential store.
const SERVICE: &str = "io.narl.protonsift";
/// From `packaging/io.narl.proton-sift.policy`.
#[cfg(target_os = "linux")]
const POLKIT_ACTION: &str = "io.narl.proton-sift.unlock";
/// Without a click or a key for this long, the app locks itself.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// More than anyone looks through.
const MOST_SETS: usize = 300;
const SIDEBAR: f32 = 210.0;
/// Below this width the sidebar turns into a row on top.
const NARROW: f32 = 760.0;

type Outcome<T> = Result<T, String>;

#[derive(Clone)]
pub enum Message {
    Theme(iced::theme::Mode),
    Size(iced::Size),
    Active,
    Tick,
    Status(Outcome<Status>),
    Retry,
    WithoutKeyring,
    Username(String),
    Password(String),
    Answer(String),
    Submit,
    CancelSignIn,
    SignedIn(Outcome<SignIn>),
    OpenVerification,
    Unlock,
    Unlocked(Outcome<bool>),
    Scan(bool),
    Compare,
    StopScan,
    Scanned(Result<(), Option<String>>),
    /// A step of what waits is done, and whether there is more.
    Worked(bool),
    /// The window should close.
    Close(window::Id),
    Lock,
    Wipe,
    Wiped(Outcome<()>),
    Go(Page),
    /// Look into a folder on the map, or at the whole Drive.
    Enter(Option<Id>),
    AskSignOut(bool),
    Manage(manage::Message),
    SignOut,
    SignedOut(Outcome<()>),
}

#[derive(Clone, PartialEq)]
enum Screen {
    Starting,
    NoKeyring,
    SignIn(SignIn),
    Locked,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Map,
    Chunks,
    Duplicates,
    Computers,
    Trash,
}

impl Page {
    const ALL: [Self; 6] = [
        Self::Overview,
        Self::Map,
        Self::Chunks,
        Self::Duplicates,
        Self::Computers,
        Self::Trash,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Map => "Space map",
            Self::Chunks => "Big chunks",
            Self::Duplicates => "Duplicates",
            Self::Computers => "Computers",
            Self::Trash => "Trash",
        }
    }
}

/// What runs in the background, one at a time.
pub enum Work {
    Scan {
        from_start: bool,
    },
    /// Read the details that duplicates are found by.
    Compare,
}

/// The index and what the pages read from it.
pub struct Shown {
    pub index: Arc<Index>,
    pub overview: Overview,
    pub chunks: Vec<Chunk>,
    pub duplicates: DuplicatesPage,
    pub trash: TrashPage,
    pub empty_folders: Vec<Id>,
}

impl Shown {
    fn new(index: Arc<Index>) -> Self {
        Self {
            overview: index.overview(),
            chunks: index.chunks(now()),
            duplicates: index.duplicates_page(MOST_SETS),
            trash: index.trash_page(MOST_SETS),
            empty_folders: index.empty_folders(),
            index,
        }
    }
}

pub struct App {
    runtime: Handle,
    /// `None` in the demo.
    pub engine: Option<Arc<Engine>>,
    screen: Screen,
    username: String,
    password: String,
    answer: String,
    busy: bool,
    pub error: Option<String>,
    pub shown: Option<Shown>,
    pub page: Page,
    /// The folder on the map.
    pub at: Option<Id>,
    pub manage: Manage,
    pub scanning: bool,
    /// Waiting actions are being done.
    pub working: bool,
    /// To be closed once that is over.
    closing: Option<window::Id>,
    progress: Arc<Mutex<Option<Progress>>>,
    /// The page for a CAPTCHA. Deleted when it goes out of use.
    verification: Option<browser_captcha::Page>,
    asking_sign_out: bool,
    last_active: Instant,
    width: f32,
    theme: Theme,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs().try_into().unwrap_or(i64::MAX))
}

fn engine(secrets: Arc<dyn SecretStore>) -> Option<Arc<Engine>> {
    let dirs = directories::ProjectDirs::from("io", "narl", "Proton Sift")?;
    let config = sift_drive::config();
    Some(Arc::new(Engine::new(
        config,
        dirs.data_local_dir(),
        secrets,
    )))
}

impl App {
    pub fn boot(demo: Option<&str>, runtime: Handle) -> (Self, Task<Message>) {
        let mut app = Self {
            runtime,
            engine: None,
            screen: Screen::Starting,
            username: String::new(),
            password: String::new(),
            answer: String::new(),
            busy: false,
            error: None,
            shown: None,
            page: Page::Overview,
            at: None,
            manage: Manage::default(),
            scanning: false,
            working: false,
            closing: None,
            progress: Arc::default(),
            verification: None,
            asking_sign_out: false,
            last_active: Instant::now(),
            width: 1080.0,
            theme: design::theme(iced::theme::Mode::Dark),
        };
        let theme = iced::system::theme().map(Message::Theme);
        if let Some(name) = demo {
            app.shown = Some(Shown::new(Arc::new(Index::demo(now()))));
            app.screen = match name {
                "sign-in" => Screen::SignIn(SignIn::Done),
                "locked" => Screen::Locked,
                _ => Screen::Open,
            };
            app.page = match name {
                "map" | "folder" | "select" => Page::Map,
                "chunks" | "queue" => Page::Chunks,
                "duplicates" => Page::Duplicates,
                "computers" => Page::Computers,
                "trash" | "question" => Page::Trash,
                _ => Page::Overview,
            };
            if name == "folder" || name == "select" {
                let index = app.shown.as_ref().map(|shown| &shown.index);
                app.at = index.and_then(|index| {
                    Some(
                        index
                            .chunks(now())
                            .iter()
                            .find(|c| c.folder && !c.place.is_empty())?
                            .id
                            .clone(),
                    )
                });
            }
            if name == "select"
                && let (Some(shown), Some(at)) = (&app.shown, &app.at)
            {
                app.manage.pick_for_demo(&shown.index, at);
            }
            if name == "queue" {
                app.manage.wait_for_demo(app.shown.as_ref());
            }
            if name == "question" {
                app.manage.ask_for_demo(app.shown.as_ref());
            }
            return (app, theme);
        }
        // Windows limits the length of one entry, so long values are split.
        app.engine = engine(Arc::new(Chunked::new(KeyringStore::new(SERVICE))));
        let start = app.check_status();
        (app, Task::batch([theme, start]))
    }

    pub fn theme(&self) -> Theme {
        self.theme.clone()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut all = vec![
            iced::system::theme_changes().map(Message::Theme),
            window::close_requests().map(Message::Close),
            window::resize_events().map(|(_, size)| Message::Size(size)),
        ];
        if self.scanning {
            // Fast enough to look alive. The scan itself reports far more often.
            all.push(iced::time::every(Duration::from_millis(150)).map(|_| Message::Tick));
        }
        if self.screen == Screen::Open && self.engine.is_some() {
            all.push(iced::time::every(Duration::from_secs(10)).map(|_| Message::Tick));
            all.push(iced::event::listen_with(|event, _, _| match event {
                iced::Event::Mouse(mouse::Event::ButtonPressed(_))
                | iced::Event::Mouse(mouse::Event::WheelScrolled { .. })
                | iced::Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
                    Some(Message::Active)
                }
                _ => None,
            }));
        }
        Subscription::batch(all)
    }

    /// Run `work` with the engine on the background threads.
    pub fn with_engine<T, F>(
        &self,
        work: impl FnOnce(Arc<Engine>) -> F,
        done: impl Fn(Result<T, Error>) -> Message + Send + 'static,
    ) -> Task<Message>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, Error>> + Send + 'static,
    {
        let Some(engine) = &self.engine else {
            return Task::none();
        };
        let job = self.runtime.spawn(work(engine.clone()));
        Task::perform(job, move |result| {
            done(result.unwrap_or(Err(Error::Stopped)))
        })
    }

    fn check_status(&self) -> Task<Message> {
        self.with_engine(
            |engine| async move { blocking(move || engine.status()).await },
            |result| Message::Status(said(result)),
        )
    }

    fn forget_input(&mut self) {
        self.password.zeroize();
        self.answer.zeroize();
        self.verification = None;
    }

    fn close(&mut self, screen: Screen) {
        self.forget_input();
        self.shown = None;
        self.at = None;
        self.page = Page::Overview;
        self.asking_sign_out = false;
        self.manage = Manage::default();
        self.screen = screen;
    }

    fn lock(&mut self) {
        if let Some(engine) = &self.engine {
            engine.lock();
            self.close(Screen::Locked);
        }
    }

    pub fn scan(&mut self, work: Work) -> Task<Message> {
        if self.scanning || self.engine.is_none() {
            return Task::none();
        }
        self.scanning = true;
        self.error = None;
        let progress = self.progress.clone();
        self.with_engine(
            move |engine| async move {
                let report = |now| {
                    *progress.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
                };
                match work {
                    Work::Scan { from_start } => engine.scan(from_start, report).await,
                    Work::Compare => engine.compare(report).await,
                }
            },
            |result| {
                Message::Scanned(result.map_err(|error| match error {
                    Error::Stopped | Error::Locked => None,
                    error => Some(error.to_string()),
                }))
            },
        )
    }

    /// Do the next step of what waits, unless one is being done.
    pub fn work(&mut self) -> Task<Message> {
        if self.working || self.engine.is_none() {
            return Task::none();
        }
        self.working = true;
        self.with_engine(
            |engine| async move { engine.work(|_| {}).await },
            |more| Message::Worked(more.unwrap_or(false)),
        )
    }

    pub fn show_index(&mut self) {
        if let Some(engine) = &self.engine {
            self.manage.queue = engine.queue();
        }
        let index = self.engine.as_ref().and_then(|e| e.index().ok()).flatten();
        let before = std::mem::replace(&mut self.shown, index.map(Shown::new));
        // The folder on the map can be gone after an update, or in the trash.
        if let (Some(at), Some(before)) = (&self.at, before) {
            let way = before.index.trail(at).into_iter().map(|(id, _)| id);
            let way: Vec<Id> = way.collect();
            let next = self.shown.as_ref().and_then(|s| s.index.nearest(&way));
            if next != self.at {
                self.at = next;
                self.manage.left_item();
            }
        }
        if let Some(shown) = &self.shown {
            self.manage.keep_picked(&shown.index);
        }
    }

    fn opened(&mut self) -> Task<Message> {
        self.forget_input();
        self.screen = Screen::Open;
        self.last_active = Instant::now();
        self.show_index();
        self.scan(Work::Scan { from_start: false })
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Theme(mode) => self.theme = design::theme(mode),
            Message::Size(size) => self.width = size.width,
            Message::Active => self.last_active = Instant::now(),
            Message::Tick => {
                // Not during a scan: a first one can take longer than this.
                if !self.scanning && !self.working && self.last_active.elapsed() >= IDLE {
                    self.lock();
                }
            }
            Message::Status(Ok(status)) => {
                self.error = None;
                self.screen = match status {
                    Status::SignedOut => Screen::SignIn(SignIn::Done),
                    Status::Locked => Screen::Locked,
                    Status::Open => Screen::Open,
                };
            }
            Message::Status(Err(error)) => {
                self.error = Some(error);
                self.screen = Screen::NoKeyring;
            }
            Message::Retry => {
                self.screen = Screen::Starting;
                return self.check_status();
            }
            Message::WithoutKeyring => {
                self.engine = engine(Arc::new(MemoryStore::new()));
                return self.check_status();
            }
            Message::Username(value) => self.username = value,
            Message::Password(value) => {
                self.password.zeroize();
                self.password = value;
            }
            Message::Answer(value) => {
                self.answer.zeroize();
                self.answer = value;
            }
            Message::Submit => return self.submit(),
            Message::CancelSignIn => {
                if let Some(engine) = &self.engine {
                    engine.cancel_sign_in();
                }
                self.error = None;
                self.close(Screen::SignIn(SignIn::Done));
            }
            Message::SignedIn(Ok(SignIn::Done)) => {
                self.busy = false;
                return self.opened();
            }
            Message::SignedIn(Ok(next)) => {
                self.busy = false;
                self.answer.zeroize();
                self.screen = Screen::SignIn(next);
            }
            Message::SignedIn(Err(error)) => {
                self.busy = false;
                self.answer.zeroize();
                self.error = Some(error);
                // A code is used up by a try. A mailbox password is not.
                if self.screen != Screen::SignIn(SignIn::MailboxPassword) {
                    self.screen = Screen::SignIn(SignIn::Done);
                }
            }
            Message::OpenVerification => {
                if let Screen::SignIn(SignIn::Verification { url }) = &self.screen {
                    match browser_captcha::open("Proton Sift", url) {
                        Ok(page) => self.verification = Some(page),
                        Err(_) => {
                            self.error = Some(
                                "Your browser could not be opened. Check the default browser."
                                    .into(),
                            );
                        }
                    }
                }
            }
            Message::Unlock => {
                if !self.busy {
                    self.busy = true;
                    self.error = None;
                    return self.unlock();
                }
            }
            Message::Unlocked(result) => {
                self.busy = false;
                match result {
                    Ok(true) => return self.opened(),
                    Ok(false) => {}
                    Err(error) => self.error = Some(error),
                }
            }
            Message::Scan(from_start) => return self.scan(Work::Scan { from_start }),
            Message::Compare => return self.scan(Work::Compare),
            Message::StopScan => {
                if let Some(engine) = &self.engine {
                    engine.stop_scan();
                }
            }
            Message::Scanned(result) => {
                self.scanning = false;
                *self.progress.lock().unwrap_or_else(PoisonError::into_inner) = None;
                self.last_active = Instant::now();
                if self.screen == Screen::Open {
                    if let Err(error) = result {
                        self.error = error;
                    }
                    self.show_index();
                }
            }
            Message::Worked(more) => {
                self.working = false;
                self.last_active = Instant::now();
                let mut again = more;
                if self.screen == Screen::Open {
                    self.show_index();
                    // Added in the moment the last step ended.
                    again |= self.manage.queue.waiting.is_some();
                }
                if self.screen == Screen::Open && again && !self.manage.queue.paused {
                    return self.work();
                }
                if let Some(id) = self.closing.take() {
                    // What failed is worth a look first.
                    if !self.manage.queue.paused {
                        return window::close(id);
                    }
                }
            }
            Message::Close(id) => {
                if self.closing.is_some() || self.manage.queue.waiting.is_none() || !self.working {
                    return window::close(id);
                }
                self.closing = Some(id);
            }
            Message::Lock => self.lock(),
            Message::Wipe => {
                self.close(Screen::Locked);
                return self.with_engine(
                    |engine| async move { blocking(move || engine.lock_and_wipe()).await },
                    |result| Message::Wiped(said(result)),
                );
            }
            Message::Wiped(result) => self.error = result.err(),
            Message::Go(page) => self.page = page,
            Message::Manage(message) => return self.manage(message),
            Message::Enter(folder) => {
                self.at = folder;
                self.manage.left_item();
                self.page = Page::Map;
            }
            Message::AskSignOut(asking) => self.asking_sign_out = asking,
            Message::SignOut => {
                self.busy = true;
                self.close(Screen::Starting);
                return self.with_engine(
                    |engine| async move { engine.sign_out().await },
                    |result| Message::SignedOut(said(result)),
                );
            }
            Message::SignedOut(result) => {
                self.busy = false;
                self.username.zeroize();
                let error = result.err();
                self.close(match error {
                    // Something is left, so it can be tried again from there.
                    Some(_) => Screen::Locked,
                    None => Screen::SignIn(SignIn::Done),
                });
                self.error = error;
            }
        }
        Task::none()
    }

    fn submit(&mut self) -> Task<Message> {
        if self.busy || !self.can_submit() {
            return Task::none();
        }
        self.busy = true;
        self.error = None;
        let username = self.username.clone();
        let password = zeroize::Zeroizing::new(self.password.clone());
        let answer = zeroize::Zeroizing::new(self.answer.clone());
        self.with_engine(
            move |engine| async move { engine.sign_in(&username, &password, &answer).await },
            |result| Message::SignedIn(said(result)),
        )
    }

    fn can_submit(&self) -> bool {
        match &self.screen {
            Screen::SignIn(SignIn::Done) => {
                !self.username.trim().is_empty() && !self.password.is_empty()
            }
            Screen::SignIn(_) => !self.answer.trim().is_empty(),
            _ => false,
        }
    }

    #[cfg(target_os = "linux")]
    fn unlock(&self) -> Task<Message> {
        self.with_engine(
            |engine| async move {
                if !may_unlock(device_auth::authenticate(POLKIT_ACTION).await) {
                    return Ok(false);
                }
                blocking(move || engine.unlock()).await.map(|()| true)
            },
            |result| Message::Unlocked(said(result)),
        )
    }

    #[cfg(target_os = "windows")]
    fn unlock(&self) -> Task<Message> {
        use raw_window_handle::RawWindowHandle;

        let Some(engine) = self.engine.clone() else {
            return Task::none();
        };
        let runtime = self.runtime.clone();
        window::oldest()
            .and_then(|id| {
                window::run(id, |window| match window.window_handle().ok()?.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                    _ => None,
                })
            })
            .then(move |hwnd| {
                let engine = engine.clone();
                let job = runtime.spawn_blocking(move || {
                    let answer = hwnd
                        .ok_or(AuthError::Unavailable)
                        .and_then(|hwnd| device_auth::authenticate(hwnd, "Unlock Proton Sift"));
                    if !may_unlock(answer) {
                        return Ok(false);
                    }
                    engine.unlock().map(|()| true)
                });
                Task::perform(job, |result| {
                    Message::Unlocked(said(result.unwrap_or(Err(Error::Stopped))))
                })
            })
    }

    pub fn view(&self) -> Element<'_, Message> {
        match &self.screen {
            Screen::Starting => center(text("One moment…").style(design::muted)).into(),
            Screen::NoKeyring => self.no_keyring(),
            Screen::SignIn(step) => self.sign_in(step),
            Screen::Locked => self.locked(),
            Screen::Open => self.manage.over(self.open()),
        }
    }

    fn error_line(&self) -> Option<Element<'_, Message>> {
        self.error
            .as_deref()
            .map(|error| text(error).size(13).style(text::danger).into())
    }

    fn no_keyring(&self) -> Element<'_, Message> {
        dialog(
            column![
                text("No system keyring").font(design::SEMIBOLD).size(22),
                text(
                    "Sift keeps your session and its encryption key in the system keyring, \
                     and that can’t be reached. You can sign in for this session only. \
                     Nothing is kept when you close Sift then."
                )
                .size(14)
                .style(design::muted),
                button("Try again")
                    .on_press(Message::Retry)
                    .padding([10, 16])
                    .width(Length::Fill)
                    .style(design::primary),
                button("Use this session only")
                    .on_press(Message::WithoutKeyring)
                    .padding([10, 16])
                    .width(Length::Fill)
                    .style(design::quiet),
            ]
            .push(self.error_line()),
        )
    }

    fn sign_in(&self, step: &SignIn) -> Element<'_, Message> {
        let ready = !self.busy && self.can_submit();
        let field = |label: &'static str, value: &'_ str, secret: bool| {
            text_input(label, value)
                .secure(secret)
                .on_submit_maybe(ready.then_some(Message::Submit))
                .padding(12)
                .size(14)
                .style(design::input)
        };
        let mut form = column![
            design::logo(56.0),
            text("Sign in to Proton").font(design::SEMIBOLD).size(22),
        ];
        form = match step {
            SignIn::Done => form
                .push(note(
                    "Sift reads names, sizes and dates. It never downloads your files.",
                ))
                .push(field("Email or username", &self.username, false).on_input(Message::Username))
                .push(field("Password", &self.password, true).on_input(Message::Password)),
            SignIn::Code => form
                .push(note("Enter the code from your authenticator app."))
                .push(field("Code", &self.answer, false).on_input(Message::Answer)),
            SignIn::MailboxPassword => form
                .push(note("Your account has a separate mailbox password."))
                .push(field("Mailbox password", &self.answer, true).on_input(Message::Answer)),
            SignIn::Verification { .. } => form
                .push(note(
                    "Proton wants to know that you are a person. Open the page, solve the \
                     puzzle and paste the token here.",
                ))
                .push(
                    button("Open the page")
                        .on_press(Message::OpenVerification)
                        .padding([10, 16])
                        .style(design::quiet),
                )
                .push(field("Token", &self.answer, false).on_input(Message::Answer)),
        };
        form = form.push(self.error_line()).push(
            button(
                text(if self.busy {
                    "Signing in…"
                } else {
                    "Continue"
                })
                .width(Length::Fill)
                .align_x(Alignment::Center),
            )
            .on_press_maybe(ready.then_some(Message::Submit))
            .padding([10, 16])
            .width(Length::Fill)
            .style(design::primary),
        );
        if *step != SignIn::Done {
            form = form.push(
                button("Start again")
                    .on_press_maybe((!self.busy).then_some(Message::CancelSignIn))
                    .padding([10, 16])
                    .style(design::quiet),
            );
        }
        dialog(form.push(note(
            "Unofficial app, not made or endorsed by Proton. Your password is not saved.",
        )))
    }

    fn locked(&self) -> Element<'_, Message> {
        dialog(
            column![
                design::logo(56.0),
                text("Sift is locked").font(design::SEMIBOLD).size(22),
                note("Your index is encrypted, and its key is not in memory."),
                button(
                    text(if self.busy { "Unlocking…" } else { "Unlock" })
                        .width(Length::Fill)
                        .align_x(Alignment::Center)
                )
                .on_press_maybe((!self.busy).then_some(Message::Unlock))
                .padding([10, 16])
                .width(Length::Fill)
                .style(design::primary),
                button("Sign out")
                    .on_press_maybe((!self.busy).then_some(Message::SignOut))
                    .padding([10, 16])
                    .style(design::quiet),
            ]
            .push(self.error_line()),
        )
    }

    fn open(&self) -> Element<'_, Message> {
        let live = self.engine.is_some();
        let action = |label: &'static str, message: Message| {
            button(text(label).size(14))
                .on_press_maybe(live.then_some(message))
                .padding([8, 12])
                .style(design::quiet)
        };
        let narrow = self.width < NARROW;
        let actions = [
            action("Lock", Message::Lock),
            action("Lock and erase index", Message::Wipe),
            action("Sign out", Message::AskSignOut(true)),
        ];
        let padding = if narrow { 16 } else { 24 };
        let content: Element<'_, Message> = match (self.page, &self.shown) {
            // The map fills the window instead of scrolling.
            (Page::Map, Some(shown)) => container(self.map_page(shown)).padding(padding).into(),
            _ => scrollable(
                container(self.scrolling_page())
                    .max_width(860)
                    .padding(padding),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        };
        let pages = Page::ALL.map(|page| {
            button(text(page.label()).size(14))
                .on_press(Message::Go(page))
                .padding([8, 12])
                .style(if page == self.page {
                    design::selected
                } else {
                    design::quiet
                })
        });
        let brand = row![
            design::logo(28.0),
            text("Proton Sift").font(design::SEMIBOLD).size(16)
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        if narrow {
            let mut bar = row![brand, Space::new().width(Length::Fill)]
                .spacing(4)
                .align_y(Alignment::Center);
            for action in actions {
                bar = bar.push(action);
            }
            return column![
                container(bar)
                    .padding([10, 16])
                    .width(Length::Fill)
                    .style(design::sidebar),
                container(Row::with_children(pages.map(Element::from)).spacing(4))
                    .padding([4, 16])
                    .width(Length::Fill)
                    .style(design::sidebar),
                content
            ]
            .into();
        }
        let mut side = column![brand, Space::new().height(12)].spacing(4);
        for page in pages {
            side = side.push(page.width(Length::Fill));
        }
        side = side.push(Space::new().height(Length::Fill));
        for action in actions {
            side = side.push(action.width(Length::Fill));
        }
        row![
            container(side)
                .padding(16)
                .width(SIDEBAR)
                .height(Length::Fill)
                .style(design::sidebar),
            content
        ]
        .into()
    }

    fn scrolling_page(&self) -> Element<'_, Message> {
        let mut page = Column::new().spacing(16);
        if self.asking_sign_out {
            page = page.push(card(
                column![
                    text("Sign out?").font(design::SEMIBOLD).size(17),
                    note("This erases the index, its key and your session from this computer. Your Drive stays as it is."),
                    row![
                        button("Sign out")
                            .on_press(Message::SignOut)
                            .padding([8, 14])
                            .style(design::primary),
                        button("Cancel")
                            .on_press(Message::AskSignOut(false))
                            .padding([8, 14])
                            .style(design::quiet),
                    ]
                    .spacing(8)
                ]
                .spacing(12),
            ));
        }
        page = page.push(self.heading());
        page = page
            .push(self.error_line())
            .extend(self.manage.waiting(self.working, self.closing.is_some()));
        let Some(shown) = &self.shown else {
            return page
                .push(card(
                    column![
                        text("Reading your Drive for the first time")
                            .font(design::SEMIBOLD)
                            .size(17),
                        note(
                            "This takes a while with many files. Later, only what changed is read."
                        ),
                    ]
                    .spacing(8),
                ))
                .into();
        };

        page.push(match self.page {
            Page::Overview | Page::Map => overview_page(&shown.overview),
            Page::Chunks => self.chunks_page(shown),
            Page::Duplicates => self.duplicates_page(&shown.duplicates),
            Page::Computers => computers_page(&shown.overview),
            Page::Trash => self.trash_page(&shown.trash),
        })
        .into()
    }

    fn map_page<'a>(&'a self, shown: &'a Shown) -> Element<'a, Message> {
        let index = &*shown.index;
        let trail = self.at.as_ref().map(|id| index.trail(id));
        let trail = trail.unwrap_or_default();
        let mut path = Row::new().align_y(Alignment::Center).push(crumb(
            "Drive".into(),
            (!trail.is_empty()).then_some(Message::Enter(None)),
        ));
        let here = trail.len().saturating_sub(1);
        for (depth, (id, name)) in trail.into_iter().enumerate() {
            path = path.push(text("›").style(design::muted)).push(crumb(
                name,
                (depth < here).then_some(Message::Enter(Some(id))),
            ));
        }
        let can_pick = self.at.as_ref().and_then(|at| index.item(at));
        let can_pick = can_pick.is_some_and(|item| item.can_pick);
        let map = responsive(move |size| {
            let tiles = index.map(self.at.as_deref(), size.width, size.height);
            if tiles.is_empty() {
                return center(note("Nothing in here uses space.")).into();
            }
            stack(tiles.into_iter().map(|t| tile(t, &self.manage, can_pick))).into()
        });
        column![self.heading()]
            .push(self.error_line())
            .extend(self.manage.waiting(self.working, self.closing.is_some()))
            .push(path.wrap())
            .push(self.item_bar(index))
            .push(container(map).width(Length::Fill).height(Length::Fill))
            .spacing(12)
            .into()
    }

    fn heading(&self) -> Element<'_, Message> {
        let title = text(self.page.label()).font(design::SEMIBOLD).size(26);
        if self.scanning {
            let progress = *self.progress.lock().unwrap_or_else(PoisonError::into_inner);
            let said = progress.map_or_else(|| "Starting".into(), |p| p.text());
            return row![
                title,
                Space::new().width(Length::Fill),
                text(said).size(13).style(design::muted),
                button(text("Stop").size(14))
                    .on_press(Message::StopScan)
                    .padding([8, 12])
                    .style(design::quiet),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into();
        }
        let scanned = self
            .shown
            .as_ref()
            .map(|s| format!("Updated {}", ago(now() - s.overview.scanned_at)));
        let live = self.engine.is_some();
        row![title, Space::new().width(Length::Fill)]
            .push(scanned.map(|said| text(said).size(13).style(design::muted)))
            .push(
                button(text("Read everything again").size(14))
                    .on_press_maybe(live.then_some(Message::Scan(true)))
                    .padding([8, 12])
                    .style(design::quiet),
            )
            .push(
                button(text("Update").size(14))
                    .on_press_maybe(live.then_some(Message::Scan(false)))
                    .padding([8, 14])
                    .style(design::primary),
            )
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
    }
}

fn overview_page(overview: &Overview) -> Element<'_, Message> {
    let quota = overview.quota;
    let mut page = Column::new().spacing(16);
    page = page.push(card(
        column![
            row![
                text(human_bytes(overview.drive))
                    .font(design::SEMIBOLD)
                    .size(30),
                text("in Drive").size(14).style(design::muted),
            ]
            .spacing(8)
            .align_y(Alignment::End),
            bar(quota.used, quota.max),
            note(format!(
                "Your Proton account uses {} of {}, with mail and everything else.",
                human_bytes(quota.used),
                human_bytes(quota.max)
            )),
        ]
        .push(incomplete(overview.unreadable).map(|warning| {
            text(warning).size(13).style(|theme: &Theme| text::Style {
                color: Some(theme.palette().warning),
            })
        }))
        .spacing(12),
    ));

    let places = overview.roots.iter().map(|root| {
        let detail = match &root.kind {
            RootKind::Computer {
                last_sync: Some(time),
                ..
            } => format!("{} · synced {}", root.detail(), ago(now() - time)),
            _ => root.detail(),
        };
        usage(&root.name, detail, root.total.bytes, overview.drive)
    });
    page = page.push(section("Places", places));
    let types = overview.categories.iter().map(|c| {
        let detail = count(c.files, "file", "files");
        usage(c.category.label(), detail, c.bytes, overview.drive)
    });
    page.push(section("File types", types)).into()
}

fn computers_page(overview: &Overview) -> Element<'_, Message> {
    let mut rows = overview
        .roots
        .iter()
        .filter_map(|root| match &root.kind {
            RootKind::Computer { last_sync, .. } => Some((root, *last_sync)),
            _ => None,
        })
        .peekable();
    if rows.peek().is_none() {
        return card(note("No computer syncs with this Drive."));
    }
    card(
        Column::with_children(rows.map(|(root, last_sync)| {
            let synced = last_sync.map_or_else(
                || "Never synced".into(),
                |time| format!("Synced {}", ago(now() - time)),
            );
            row![
                usage(
                    &root.name,
                    format!("{} · {synced}", root.detail()),
                    root.total.bytes,
                    overview.drive
                ),
                button(text("Look inside").size(13))
                    .on_press(Message::Enter(Some(root.id.clone())))
                    .padding([6, 10])
                    .style(design::quiet),
            ]
            .spacing(16)
            .align_y(Alignment::Center)
            .into()
        }))
        .spacing(16),
    )
}

fn crumb<'a>(name: String, enter: Option<Message>) -> Element<'a, Message> {
    button(text(name).size(14))
        .on_press_maybe(enter)
        .padding([4, 8])
        .style(design::quiet)
        .into()
}

fn tile<'a>(tile: Tile, manage: &Manage, can_pick: bool) -> Element<'a, Message> {
    const GAP: f32 = 2.0;
    let rect = tile.rect;
    let (width, height) = ((rect.width - GAP).max(1.0), (rect.height - GAP).max(1.0));
    // Half a line of text helps nobody.
    let label = (width > 40.0 && height > 22.0).then(|| {
        let mut label = column![
            text(tile.name)
                .size(13)
                .wrapping(text::Wrapping::None)
                .font(design::SEMIBOLD)
        ];
        if height > 40.0 {
            label = label.push(text(human_bytes(tile.bytes)).size(12));
        }
        label
    });
    let look = match (
        tile.folder,
        tile.id.as_ref().is_some_and(|id| manage.marks(id)),
    ) {
        (true, false) => design::folder_tile,
        (true, true) => design::chosen_folder_tile,
        (false, false) => design::file_tile,
        (false, true) => design::chosen_tile,
    };
    let pick = |id: &Id| Message::Manage(manage::Message::Pick(id.clone()));
    let press = tile.id.as_ref().map(|id| {
        if manage.picked.is_some() {
            pick(id)
        } else if tile.folder {
            Message::Enter(Some(id.clone()))
        } else {
            Message::Manage(manage::Message::Choose(Some(id.clone())))
        }
    });
    let hold = tile.id.as_ref().filter(|_| can_pick).map(pick);
    let tile = button(container(label).clip(true))
        .on_press_maybe(press)
        .padding([4, 6])
        .width(width)
        .height(height)
        .clip(true)
        .style(look);
    let mut area = mouse_area(tile);
    if let Some(hold) = hold {
        area = area.on_right_press(hold);
    }
    pin(area).x(rect.x).y(rect.y).into()
}

/// A system that cannot ask at all leaves the credential store as the only
/// guard, as it is for other apps.
fn may_unlock(answer: Result<(), AuthError>) -> bool {
    matches!(answer, Ok(()) | Err(AuthError::Unavailable))
}

/// Key store calls wait for the system, sometimes for the user.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or(Err(Error::Stopped))
}

fn said<T>(result: Result<T, Error>) -> Outcome<T> {
    result.map_err(|error| error.to_string())
}

pub fn ago(seconds: i64) -> String {
    let seconds = u64::try_from(seconds).unwrap_or(0);
    match seconds {
        0..60 => "just now".into(),
        60..3_600 => format!("{} ago", count(seconds / 60, "minute", "minutes")),
        3_600..86_400 => format!("{} ago", count(seconds / 3_600, "hour", "hours")),
        _ => format!("{} ago", count(seconds / 86_400, "day", "days")),
    }
}

pub fn note<'a>(content: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(content).size(13).style(design::muted).into()
}

fn dialog<'a>(content: Column<'a, Message>) -> Element<'a, Message> {
    center(scrollable(
        container(content.spacing(16))
            .padding(28)
            .width(400)
            .style(design::card),
    ))
    .padding(16)
    .into()
}

pub fn card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding(20)
        .width(Length::Fill)
        .style(design::card)
        .into()
}

fn bar<'a>(part: u64, whole: u64) -> Element<'a, Message> {
    let share = if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64) as f32
    };
    progress_bar(0.0..=1.0, share)
        .girth(8)
        .style(design::bar)
        .into()
}

fn usage<'a>(name: &'a str, detail: String, bytes: u64, whole: u64) -> Element<'a, Message> {
    column![
        row![
            text(name).size(14).width(Length::Fill),
            text(human_bytes(bytes)).font(design::SEMIBOLD).size(14),
        ]
        .spacing(12),
        bar(bytes, whole),
        note(detail),
    ]
    .spacing(6)
    .into()
}

fn section<'a>(
    title: &'static str,
    rows: impl Iterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    card(
        column![text(title).font(design::SEMIBOLD).size(17)]
            .push(Column::with_children(rows).spacing(16))
            .spacing(16),
    )
}

#[cfg(test)]
mod tests {
    use super::ago;

    #[test]
    fn times_read_naturally() {
        for (seconds, expected) in [
            (-5, "just now"),
            (59, "just now"),
            (60, "1 minute ago"),
            (7_200, "2 hours ago"),
            (86_400 * 540, "540 days ago"),
        ] {
            assert_eq!(ago(seconds), expected);
        }
    }
}
