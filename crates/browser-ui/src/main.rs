#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod profile;

use browser_adblock::FilterList;
use browser_core::{Session, Tab, NEW_TAB};
use engine::Engine;
use profile::{Download, Profile};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
use tao::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Fullscreen, Window, WindowBuilder},
};
use windows::{
    core::HSTRING,
    Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR},
};
use wry::{Rect, WebView};

const TOOLBAR_HEIGHT: u32 = 94;
const MAX_TABS: usize = 300;

#[derive(Deserialize, Debug)]
#[serde(tag = "action", content = "value", rename_all = "snake_case")]
enum Command {
    Navigate(String),
    Activate(u64),
    CloseTab(u64),
    Pin(u64),
    Group((u64, String)),
    NewTab,
    CloseActive,
    NextTab,
    PreviousTab,
    Reopen,
    Bookmark,
    RemoveBookmark(String),
    Ready,
    FocusAddress,
    TogglePanel,
    History,
    Bookmarks,
    Panel(bool),
    Downloads,
    Back,
    Forward,
    Reload,
    Fullscreen,
    Escape,
    ToggleBlock,
    ToggleTheme,
    RefreshFilters,
}

enum AppEvent {
    Command(Command),
    Popup(String),
    PageChanged { id: u64, visit: bool },
    Download(Download),
    FiltersLoaded(FilterList),
    FiltersRefreshed(Result<FilterList, String>),
}

struct App {
    profile: Rc<RefCell<Profile>>,
    dir: PathBuf,
    engine: Engine,
    window: Window,
    toolbar: WebView,
    tabs: HashMap<u64, WebView>,
    closed: Vec<Tab>,
    panel: bool,
    ready: bool,
    dirty: Option<Instant>,
    status: String,
    refreshing: bool,
    proxy: tao::event_loop::EventLoopProxy<AppEvent>,
}

fn main() {
    if let Err(error) = run() {
        let title = HSTRING::from("Velocity");
        let message = HSTRING::from(format!(
            "Velocity could not start.\n\n{error}\n\nMicrosoft Edge WebView2 Runtime is required."
        ));
        unsafe { MessageBoxW(None, &message, &title, MB_ICONERROR) };
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (dir, lock, data) = profile::open()?;
    let events = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = events.create_proxy();
    let mut builder = WindowBuilder::new()
        .with_title("Velocity")
        .with_visible(false)
        .with_min_inner_size(LogicalSize::new(440, 340));
    if let Some(monitor) = events.primary_monitor() {
        let screen = monitor.size();
        let position = monitor.position();
        let scale = monitor.scale_factor();
        let size = PhysicalSize::new(
            (screen.width * 4 / 5).min((1240.0 * scale) as u32),
            (screen.height * 3 / 4).min((760.0 * scale) as u32),
        );
        builder = builder
            .with_inner_size(size)
            .with_position(PhysicalPosition::new(
                position.x + ((screen.width - size.width) / 2) as i32,
                position.y + ((screen.height - size.height) / 2) as i32,
            ));
    }
    let window = builder.build(&events)?;
    window.set_maximized(data.maximized);
    let profile = Rc::new(RefCell::new(data));
    let engine = Engine::new(proxy.clone(), dir.join("WebView2"), profile.clone());
    let toolbar = engine.toolbar(
        &window,
        rect(
            window.inner_size().to_logical(window.scale_factor()),
            0,
            TOOLBAR_HEIGHT,
        ),
    )?;
    let mut app = App {
        profile,
        dir: dir.clone(),
        engine,
        window,
        toolbar,
        tabs: HashMap::new(),
        closed: Vec::new(),
        panel: false,
        ready: false,
        dirty: None,
        status: String::new(),
        refreshing: false,
        proxy: proxy.clone(),
    };
    app.window.set_visible(true);
    if let Some(url) = std::env::args().nth(1) {
        app.open_tab(Session::validate_url(&url).unwrap_or_else(|_| NEW_TAB.to_owned()));
    } else if let Some(id) = app.active_id() {
        app.switch_to(id);
    }

    std::thread::spawn(move || {
        let Some(lists) = load_filters(&dir) else {
            return;
        };
        let _ = proxy.send_event(AppEvent::FiltersLoaded(lists));
    });

    events.run(move |event, _, flow| {
        let _lock = &lock;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                app.profile.borrow_mut().maximized = app.window.is_maximized();
                app.flush();
                *flow = ControlFlow::Exit;
                return;
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. },
                ..
            } => app.layout(),
            Event::UserEvent(event) => app.handle(event),
            Event::MainEventsCleared
                if app.dirty.is_some_and(|deadline| deadline <= Instant::now()) =>
            {
                app.flush()
            }
            _ => {}
        }
        *flow = app.dirty.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
    });
}

fn load_filters(dir: &std::path::Path) -> Option<FilterList> {
    let list_dir = dir.join("filters");
    let texts: Vec<_> = ["easylist.txt", "easyprivacy.txt", "custom.txt"]
        .into_iter()
        .filter_map(|name| {
            let path = list_dir.join(name);
            if fs::metadata(&path).ok()?.len() > 16 * 1024 * 1024 {
                return None;
            }
            fs::read_to_string(path).ok()
        })
        .collect();
    (!texts.is_empty()).then(|| FilterList::from_lists(texts))
}

fn refresh_filters(dir: &std::path::Path) -> Result<FilterList, Box<dyn std::error::Error>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let folder = dir.join("filters");
    let lists = ["easylist.txt", "easyprivacy.txt"];
    let mut downloaded = Vec::new();
    for name in lists {
        let body = agent
            .get(format!("https://easylist.to/easylist/{name}"))
            .call()?
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_string()?;
        if !body.starts_with("[Adblock") {
            return Err(format!("Unexpected format for {name}").into());
        }
        downloaded.push((name, body));
    }
    fs::create_dir_all(&folder)?;
    for (name, body) in downloaded {
        let temp = folder.join(format!("{name}.tmp"));
        fs::write(&temp, body)?;
        fs::rename(temp, folder.join(name))?;
    }
    load_filters(dir).ok_or_else(|| "No valid filter list was found".into())
}

impl App {
    fn active_id(&self) -> Option<u64> {
        self.profile.borrow().session.active_tab
    }
    fn active(&self) -> Option<&WebView> {
        self.tabs.get(&self.active_id()?)
    }

    fn page_bounds(&self) -> Rect {
        let size: LogicalSize<u32> = self
            .window
            .inner_size()
            .to_logical(self.window.scale_factor());
        let top = if self.window.fullscreen().is_some() {
            0
        } else if self.panel {
            size.height.min(390)
        } else {
            TOOLBAR_HEIGHT.min(size.height)
        };
        rect(size, top, size.height.saturating_sub(top))
    }

    fn layout(&self) {
        let bounds = self.page_bounds();
        let size = self
            .window
            .inner_size()
            .to_logical::<u32>(self.window.scale_factor());
        let top = bounds
            .position
            .to_logical::<u32>(self.window.scale_factor())
            .y;
        let _ = self.toolbar.set_visible(self.window.fullscreen().is_none());
        if top > 0 {
            let _ = self.toolbar.set_bounds(rect(size, 0, top));
        }
        if let Some(view) = self.active() {
            let _ = view.set_bounds(bounds);
        }
    }

    fn switch_to(&mut self, id: u64) -> bool {
        let Some(tab) = self
            .profile
            .borrow()
            .session
            .tabs
            .iter()
            .find(|tab| tab.id == id)
            .cloned()
        else {
            return false;
        };
        if !self.tabs.contains_key(&id) {
            let bounds = self.page_bounds();
            match self
                .engine
                .page(&self.window, &self.toolbar, id, bounds, &tab.url)
            {
                Ok(view) => {
                    self.tabs.insert(id, view);
                }
                Err(error) => {
                    self.status = format!("Could not open tab: {error}");
                    return false;
                }
            }
        }
        let previous = self.active_id();
        if previous != Some(id) {
            if let Some(view) = self.active() {
                let _ = view.set_visible(false);
            }
        }
        self.profile.borrow_mut().session.activate(id);
        self.layout();
        if let Some(view) = self.active() {
            let _ = view.set_visible(true);
        }
        self.changed();
        true
    }

    fn open_tab(&mut self, url: String) {
        let old = self.active_id();
        let id = {
            let mut profile = self.profile.borrow_mut();
            if profile.session.tabs.len() >= MAX_TABS {
                self.status = "Tab limit reached".into();
                return;
            }
            let id = profile.session.open_tab(url);
            if let Some(old) = old {
                profile.session.activate(old);
            }
            id
        };
        if !self.switch_to(id) {
            self.profile.borrow_mut().session.close_tab(id);
        }
    }

    fn close_tab(&mut self, id: u64) {
        let target = {
            let data = self.profile.borrow();
            let tabs = &data.session.tabs;
            let Some(index) = tabs.iter().position(|tab| tab.id == id) else {
                return;
            };
            if data.session.active_tab != Some(id) {
                None
            } else {
                tabs.get(index + 1)
                    .or_else(|| index.checked_sub(1).and_then(|index| tabs.get(index)))
                    .map(|tab| tab.id)
            }
        };
        if target.is_none() && self.profile.borrow().session.tabs.len() == 1 {
            self.open_tab(NEW_TAB.into());
        } else if let Some(target) = target {
            if !self.switch_to(target) {
                return;
            }
        }
        let closed = {
            let mut data = self.profile.borrow_mut();
            let tab = data.session.tabs.iter().find(|tab| tab.id == id).cloned();
            data.session.close_tab(id).then_some(tab).flatten()
        };
        if let Some(tab) = closed {
            self.tabs.remove(&id);
            self.closed.push(tab);
            if self.closed.len() > 30 {
                self.closed.remove(0);
            }
            self.changed();
        }
    }

    fn changed(&mut self) {
        self.dirty = Some(Instant::now() + Duration::from_millis(450));
    }

    fn flush(&mut self) {
        self.dirty = None;
        if let Err(error) = profile::save(&self.dir, &self.profile.borrow()) {
            self.status = format!("Could not save session: {error}");
            self.render();
        }
    }

    fn handle(&mut self, event: AppEvent) {
        match event {
            AppEvent::Command(command) => self.command(command),
            AppEvent::Popup(url) => self.open_tab(url),
            AppEvent::Download(download) => {
                let mut profile = self.profile.borrow_mut();
                profile.downloads.insert(0, download);
                profile.downloads.truncate(100);
                drop(profile);
                self.changed();
            }
            AppEvent::PageChanged { id, visit } => {
                let Some(view) = self.tabs.get(&id) else {
                    return;
                };
                let Ok(url) = view.url() else { return };
                let title = engine::title(view)
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(|| {
                        if url == NEW_TAB {
                            "New tab".into()
                        } else {
                            url.clone()
                        }
                    });
                {
                    let mut data = self.profile.borrow_mut();
                    if visit && engine::allowed(&url) {
                        data.session.record_navigation(id, &url, &title);
                    } else if let Some(tab) = data.session.tabs.iter_mut().find(|tab| tab.id == id)
                    {
                        if url == tab.url {
                            tab.title = title;
                        }
                    }
                }
                self.changed();
            }
            AppEvent::FiltersLoaded(filters) => {
                if !self.refreshing {
                    self.engine.set_filters(filters);
                }
                return;
            }
            AppEvent::FiltersRefreshed(result) => {
                self.refreshing = false;
                match result {
                    Ok(filters) => {
                        self.engine.set_filters(filters);
                        self.status = "EasyList and EasyPrivacy updated".into();
                        if let Some(view) = self.active() {
                            let _ = view.reload();
                        }
                    }
                    Err(error) => self.status = format!("Filter update failed: {error}"),
                }
            }
        }
        self.render();
    }

    fn command(&mut self, command: Command) {
        let active = self.active_id();
        match command {
            Command::Ready => self.ready = true,
            Command::Navigate(address) => match Session::validate_url(&address) {
                Ok(url) if engine::allowed(&url) => {
                    if let Some(view) = self.active() {
                        let _ = view.load_url(&url);
                        let _ = view.focus();
                    }
                    self.status.clear();
                }
                _ => self.status = "Enter an HTTP or HTTPS address".into(),
            },
            Command::Activate(id) => {
                if self.switch_to(id) {
                    if let Some(view) = self.active() {
                        let _ = view.focus();
                    }
                }
            }
            Command::NewTab => {
                self.open_tab(NEW_TAB.into());
                self.focus_address();
            }
            Command::CloseTab(id) => self.close_tab(id),
            Command::CloseActive => {
                if let Some(id) = active {
                    self.close_tab(id);
                }
            }
            Command::NextTab | Command::PreviousTab => {
                let target = {
                    let data = self.profile.borrow();
                    let tabs = &data.session.tabs;
                    tabs.iter()
                        .position(|tab| Some(tab.id) == active)
                        .map(|index| {
                            let offset = if matches!(command, Command::NextTab) {
                                1
                            } else {
                                tabs.len() - 1
                            };
                            tabs[(index + offset) % tabs.len()].id
                        })
                };
                if let Some(id) = target {
                    self.switch_to(id);
                }
            }
            Command::Reopen => {
                if let Some(tab) = self.closed.pop() {
                    self.open_tab(tab.url);
                    if let Some(active) = self
                        .profile
                        .borrow_mut()
                        .session
                        .tabs
                        .iter_mut()
                        .find(|item| item.active)
                    {
                        active.pinned = tab.pinned;
                        active.group = tab.group;
                    }
                }
            }
            Command::Pin(id) => {
                if let Some(tab) = self
                    .profile
                    .borrow_mut()
                    .session
                    .tabs
                    .iter_mut()
                    .find(|tab| tab.id == id)
                {
                    tab.pinned = !tab.pinned;
                }
                self.changed();
            }
            Command::Group((id, group)) => {
                if let Some(tab) = self
                    .profile
                    .borrow_mut()
                    .session
                    .tabs
                    .iter_mut()
                    .find(|tab| tab.id == id)
                {
                    tab.group = group.trim().chars().take(40).collect();
                }
                self.changed();
            }
            Command::Bookmark => {
                let mut data = self.profile.borrow_mut();
                if let Some(tab) = data
                    .session
                    .tabs
                    .iter()
                    .find(|tab| tab.active && tab.url != NEW_TAB)
                    .cloned()
                {
                    if !data
                        .session
                        .bookmarks
                        .iter()
                        .any(|item| item.url == tab.url)
                    {
                        data.session.add_bookmark(tab.title, tab.url);
                    }
                }
                drop(data);
                self.changed();
            }
            Command::RemoveBookmark(url) => {
                self.profile
                    .borrow_mut()
                    .session
                    .bookmarks
                    .retain(|bookmark| bookmark.url != url);
                self.changed();
            }
            Command::Back => {
                if let Some(view) = self
                    .active()
                    .filter(|view| view.can_go_back().unwrap_or(false))
                {
                    let _ = view.go_back();
                }
            }
            Command::Forward => {
                if let Some(view) = self
                    .active()
                    .filter(|view| view.can_go_forward().unwrap_or(false))
                {
                    let _ = view.go_forward();
                }
            }
            Command::Reload => {
                if let Some(view) = self.active() {
                    let _ = view.reload();
                }
            }
            Command::FocusAddress => self.focus_address(),
            Command::TogglePanel => {
                self.panel = !self.panel;
                self.layout();
            }
            Command::History | Command::Bookmarks => {
                self.panel = true;
                self.layout();
                let _ = self
                    .toolbar
                    .evaluate_script(if matches!(command, Command::History) {
                        "showPane('history')"
                    } else {
                        "showPane('bookmarks')"
                    });
            }
            Command::Panel(show) => {
                self.panel = show;
                self.layout();
            }
            Command::Downloads => {
                if let Some(view) = self.active() {
                    engine::open_downloads(view);
                }
            }
            Command::Fullscreen | Command::Escape => {
                if self.window.fullscreen().is_some() {
                    self.window.set_fullscreen(None);
                } else if matches!(command, Command::Fullscreen) {
                    self.window.set_fullscreen(Some(Fullscreen::Borderless(
                        self.window.current_monitor(),
                    )));
                } else {
                    self.panel = false;
                }
                self.layout();
            }
            Command::ToggleBlock => {
                if let Some(host) = self.current_host() {
                    let mut data = self.profile.borrow_mut();
                    if !data.bypass.remove(&host) {
                        data.bypass.insert(host);
                    }
                    drop(data);
                    self.changed();
                    if let Some(view) = self.active() {
                        let _ = view.reload();
                    }
                }
            }
            Command::ToggleTheme => {
                let mut data = self.profile.borrow_mut();
                data.light = !data.light;
                drop(data);
                self.changed();
            }
            Command::RefreshFilters => {
                if self.refreshing {
                    return;
                }
                self.refreshing = true;
                self.status = "Updating EasyList and EasyPrivacy...".into();
                let dir = self.dir.clone();
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let result = refresh_filters(&dir).map_err(|error| error.to_string());
                    let _ = proxy.send_event(AppEvent::FiltersRefreshed(result));
                });
            }
        }
    }

    fn focus_address(&mut self) {
        if self.window.fullscreen().is_some() {
            self.window.set_fullscreen(None);
            self.layout();
        }
        let _ = self.toolbar.focus();
        let _ = self.toolbar.evaluate_script("focusAddress()");
    }

    fn current_host(&self) -> Option<String> {
        let data = self.profile.borrow();
        let url = url::Url::parse(&data.session.tabs.iter().find(|tab| tab.active)?.url).ok()?;
        Some(url.host_str()?.to_owned())
    }

    fn render(&self) {
        if !self.ready {
            return;
        }
        #[derive(Serialize)]
        struct State<'a> {
            tabs: &'a [Tab],
            history: Vec<&'a browser_core::HistoryEntry>,
            bookmarks: &'a [browser_core::Bookmark],
            downloads: &'a [Download],
            can_back: bool,
            can_forward: bool,
            panel: bool,
            light: bool,
            blocked: Option<bool>,
            status: &'a str,
        }
        let host = self.current_host();
        let data = self.profile.borrow();
        let state = State {
            tabs: &data.session.tabs,
            history: if self.panel {
                data.session.history.iter().take(100).collect()
            } else {
                Vec::new()
            },
            bookmarks: if self.panel {
                &data.session.bookmarks
            } else {
                &[]
            },
            downloads: if self.panel { &data.downloads } else { &[] },
            can_back: self
                .active()
                .is_some_and(|view| view.can_go_back().unwrap_or(false)),
            can_forward: self
                .active()
                .is_some_and(|view| view.can_go_forward().unwrap_or(false)),
            panel: self.panel,
            light: data.light,
            blocked: host.map(|host| !data.bypass.contains(&host)),
            status: &self.status,
        };
        if let Ok(json) = serde_json::to_string(&state) {
            let _ = self.toolbar.evaluate_script(&format!("render({json})"));
        }
    }
}

fn rect(size: LogicalSize<u32>, y: u32, height: u32) -> Rect {
    Rect {
        position: LogicalPosition::new(0, y).into(),
        size: LogicalSize::new(size.width.max(1), height.max(1)).into(),
    }
}
