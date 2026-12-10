use crate::profile::{Download, Profile};
use crate::{AppEvent, Command};
use browser_adblock::FilterList;
use browser_security::{NavigationDecision, SecurityPolicy};
use std::{cell::RefCell, path::PathBuf, rc::Rc};
use tao::{event_loop::EventLoopProxy, window::Window};
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, DownloadStartingEventHandler,
    HistoryChangedEventHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationCompletedEventHandler, SourceChangedEventHandler, WebResourceRequestedEventHandler,
};
use windows::{
    core::{w, Interface, PWSTR},
    Win32::{System::Com::IStream, UI::Input::KeyboardAndMouse::*},
};
use wry::{
    http::Response, NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

const CHROME_URL: &str = "https://velocity.localhost/";
const HTML: &str = include_str!("../assets/toolbar.html");

pub struct Engine {
    proxy: EventLoopProxy<AppEvent>,
    profile: Rc<RefCell<Profile>>,
    filters: Rc<RefCell<FilterList>>,
    context: RefCell<WebContext>,
}

pub fn allowed(url: &str) -> bool {
    SecurityPolicy::strict().check_navigation(url) == NavigationDecision::Allow
        && !url.starts_with(CHROME_URL)
}

impl Engine {
    pub fn new(
        proxy: EventLoopProxy<AppEvent>,
        dir: PathBuf,
        profile: Rc<RefCell<Profile>>,
    ) -> Self {
        Self {
            proxy,
            profile,
            filters: Rc::new(RefCell::new(FilterList::default())),
            context: RefCell::new(WebContext::new(Some(dir))),
        }
    }

    pub fn set_filters(&self, filters: FilterList) {
        self.filters.replace(filters);
    }

    pub fn toolbar(&self, window: &Window, bounds: Rect) -> wry::Result<WebView> {
        let proxy = self.proxy.clone();
        let mut context = self.context.borrow_mut();
        let view = WebViewBuilder::new_with_web_context(&mut context)
            .with_profile_name("VelocityChrome")
            .with_https_scheme(true)
            .with_custom_protocol("velocity".into(), |_, request| {
                // Only the built-in page is served under the UI origin.
                let valid = request.uri().path() == "/" && request.uri().query().is_none();
                Response::builder()
                    .status(if valid { 200 } else { 404 })
                    .header("Content-Type", "text/html; charset=utf-8")
                    .header("Content-Security-Policy", "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
                    .body(if valid { std::borrow::Cow::Borrowed(HTML.as_bytes()) } else { std::borrow::Cow::Borrowed(&[] as &[u8]) })
                    .expect("static toolbar response")
            })
            .with_bounds(bounds)
            .with_default_context_menus(false)
            .with_browser_accelerator_keys(false)
            .with_devtools(false)
        .with_navigation_handler(|url| url == CHROME_URL || url == "https://velocity.localhost/")
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_permission_handler(|_| wry::PermissionResponse::Deny)
            .with_ipc_handler(move |request| {
                if request.uri() == CHROME_URL && request.body().len() <= 64 * 1024 {
                    if let Ok(command) = serde_json::from_str::<Command>(request.body()) {
                        let _ = proxy.send_event(AppEvent::Command(command));
                    }
                }
            })
        .with_url(CHROME_URL)
            .build_as_child(window)?;
        accelerators(&view, self.proxy.clone())?;
        Ok(view)
    }

    pub fn page(
        &self,
        window: &Window,
        toolbar: &WebView,
        id: u64,
        bounds: Rect,
        url: &str,
    ) -> wry::Result<WebView> {
        let proxy = self.proxy.clone();
        let titles = self.proxy.clone();
        let downloads = self.proxy.clone();
        let view = WebViewBuilder::new()
            .with_environment(toolbar.environment())
            .with_visible(false)
            .with_focused(false)
            .with_bounds(bounds)
            .with_devtools(false)
            .with_navigation_handler(|url| allowed(&url))
            .with_new_window_req_handler(move |url, _| {
                if allowed(&url) {
                    let _ = proxy.send_event(AppEvent::Popup(url));
                }
                NewWindowResponse::Deny
            })
            .with_document_title_changed_handler(move |_| {
                let _ = titles.send_event(AppEvent::PageChanged { id, visit: false });
            })
            .with_download_completed_handler(move |url, path, success| {
                let file = path
                    .as_deref()
                    .and_then(std::path::Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned());
                let _ = downloads.send_event(AppEvent::Download(Download { url, file, success }));
            })
            .build_as_child(window)?;
        setup_page(&view, id, self.proxy.clone())?;
        network_filter(&view, self.profile.clone(), self.filters.clone())?;
        accelerators(&view, self.proxy.clone())?;
        if allowed(url) {
            view.load_url(url)?;
        }
        Ok(view)
    }
}

pub fn title(view: &WebView) -> Option<String> {
    let mut text = PWSTR::null();
    // WebView2 transfers ownership of the UTF-16 buffer to the host.
    unsafe {
        view.webview().DocumentTitle(&mut text).ok()?;
    }
    Some(take_pwstr(text))
}

pub fn open_downloads(view: &WebView) {
    if let Ok(webview) = view.webview().cast::<ICoreWebView2_9>() {
        let _ = unsafe { webview.OpenDefaultDownloadDialog() };
    }
}

fn setup_page(
    view: &WebView,
    id: u64,
    proxy: EventLoopProxy<AppEvent>,
) -> windows::core::Result<()> {
    let webview = view.webview();
    let source = proxy.clone();
    let history = proxy.clone();
    // All WebView2 callbacks run on the owning UI thread. Operations that resize or navigate
    // are queued on Tao so that they run outside of the COM callback.
    unsafe {
        let settings = webview.Settings()?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        webview.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |_, args| {
                let mut is_new = windows::core::BOOL::default();
                if let Some(args) = args {
                    args.IsNewDocument(&mut is_new)?;
                }
                let _ = source.send_event(AppEvent::PageChanged {
                    id,
                    visit: !is_new.as_bool(),
                });
                Ok(())
            })),
            &mut 0,
        )?;
        webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let mut success = windows::core::BOOL::default();
                if let Some(args) = args {
                    args.IsSuccess(&mut success)?;
                }
                let _ = proxy.send_event(AppEvent::PageChanged {
                    id,
                    visit: success.as_bool(),
                });
                Ok(())
            })),
            &mut 0,
        )?;
        webview.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                let _ = history.send_event(AppEvent::PageChanged { id, visit: false });
                Ok(())
            })),
            &mut 0,
        )?;
        // Wry registers its download callback first. Restore the renderer's native UI
        // so users retain the normal save/cancel controls.
        if let Ok(downloads) = webview.cast::<ICoreWebView2_4>() {
            downloads.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetHandled(false)?;
                    }
                    Ok(())
                })),
                &mut 0,
            )?;
        }
    }
    Ok(())
}

fn network_filter(
    view: &WebView,
    profile: Rc<RefCell<Profile>>,
    filters: Rc<RefCell<FilterList>>,
) -> windows::core::Result<()> {
    let webview = view.webview();
    let env = view.environment();
    unsafe {
        let empty = env.CreateWebResourceResponse(
            None::<&IStream>,
            204,
            w!("No Content"),
            w!("Cache-Control: no-store\r\n"),
        )?;
        webview
            .AddWebResourceRequestedFilter(w!("http://*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        webview.AddWebResourceRequestedFilter(
            w!("https://*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        )?;
        webview.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                let (Some(sender), Some(args)) = (sender, args) else {
                    return Ok(());
                };
                let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                args.ResourceContext(&mut context)?;
                let kind = match context {
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => return Ok(()),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH
                    | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST => "xmlhttprequest",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
                    _ => "other",
                };
                let mut page = PWSTR::null();
                sender.Source(&mut page)?;
                let page = take_pwstr(page);
                let Ok(origin) = url::Url::parse(&page) else {
                    return Ok(());
                };
                let Some(host) = origin.host_str() else {
                    return Ok(());
                };
                if profile.borrow().bypass.contains(host) {
                    return Ok(());
                }
                let request = args.Request()?;
                let mut uri = PWSTR::null();
                let mut method = PWSTR::null();
                request.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                request.Method(&mut method)?;
                if filters
                    .borrow()
                    .is_blocked(&uri, &page, kind, &take_pwstr(method))
                {
                    args.SetResponse(&empty)?;
                }
                Ok(())
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

fn accelerators(view: &WebView, proxy: EventLoopProxy<AppEvent>) -> windows::core::Result<()> {
    unsafe {
        view.controller().add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut event = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut event)?;
                if event != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && event != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                {
                    return Ok(());
                }
                let mut code = 0;
                args.VirtualKey(&mut code)?;
                let ctrl = GetKeyState(i32::from(VK_CONTROL.0)) < 0;
                let shift = GetKeyState(i32::from(VK_SHIFT.0)) < 0;
                let alt = GetKeyState(i32::from(VK_MENU.0)) < 0;
                let command = match (VIRTUAL_KEY(code as u16), ctrl, alt, shift) {
                    (VK_F11, false, false, false) => Command::Fullscreen,
                    (VK_F5, false, false, false) | (VK_R, true, false, false) => Command::Reload,
                    (VK_ESCAPE, false, false, false) => Command::Escape,
                    (VK_LEFT, false, true, false) => Command::Back,
                    (VK_RIGHT, false, true, false) => Command::Forward,
                    (VK_TAB, true, false, false) => Command::NextTab,
                    (VK_TAB, true, false, true) => Command::PreviousTab,
                    (VK_T, true, false, true) => Command::Reopen,
                    (VK_T, true, false, false) => Command::NewTab,
                    (VK_W, true, false, false) => Command::CloseActive,
                    (VK_L, true, false, false) => Command::FocusAddress,
                    (VK_D, true, false, false) => Command::Bookmark,
                    (VK_H, true, false, false) => Command::History,
                    (VK_J, true, false, false) => Command::Downloads,
                    _ => return Ok(()),
                };
                let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                args.PhysicalKeyStatus(&mut status)?;
                if !status.WasKeyDown.as_bool() {
                    let _ = proxy.send_event(AppEvent::Command(command));
                }
                if !matches!(VIRTUAL_KEY(code as u16), VK_ESCAPE) {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut 0,
        )
    }
}
