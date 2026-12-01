use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use webview2_com::{
    BrowserProcessExitedEventHandler, CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
    ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler,
};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        System::Com::*,
        UI::WindowsAndMessaging::*,
    },
    core::{Interface, PCWSTR, PWSTR, w},
};

use super::{MAX_ROWS, PAGE_ERROR, Target, parse_link, parse_snapshot};

const RUNTIME_ERROR: &str = "Не удалось запустить Microsoft Edge WebView2 для импорта VK. Проверь, установлен ли WebView2 Runtime.";
const TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn read(target: &Target) -> Result<super::Metadata, String> {
    // This is called by the existing import worker. All COM objects stay on
    // that STA thread and are dropped before its private data folder.
    let profile = tempfile::Builder::new()
        .prefix("gnevify-vk-")
        .tempdir()
        .map_err(|_| RUNTIME_ERROR)?;
    read_in_profile(target, profile.path())
}

fn read_in_profile(
    target: &Target,
    profile_path: &std::path::Path,
) -> Result<super::Metadata, String> {
    let _apartment = Apartment::enter()?;
    let window = Window::create()?;
    let deadline = Instant::now() + TIMEOUT;
    let (tx, rx) = mpsc::sync_channel(1);
    let profile_path: Vec<u16> =
        std::os::windows::ffi::OsStrExt::encode_wide(profile_path.as_os_str())
            .chain(std::iter::once(0))
            .collect();
    let environment_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |status, environment| {
            let _ = tx.send(status.ok().and(environment));
            Ok(())
        },
    ));
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(profile_path.as_ptr()),
            None,
            &environment_handler,
        )
        .map_err(|_| RUNTIME_ERROR)?;
    }
    let environment = receive(&rx, deadline).flatten().ok_or(RUNTIME_ERROR)?;
    let browser_exited = Rc::new(Cell::new(false));
    let exit_flag = browser_exited.clone();
    let mut exit_token = 0;
    unsafe {
        environment
            .cast::<ICoreWebView2Environment5>()
            .map_err(|_| RUNTIME_ERROR)?
            .add_BrowserProcessExited(
                &BrowserProcessExitedEventHandler::create(Box::new(move |_, _| {
                    exit_flag.set(true);
                    Ok(())
                })),
                &mut exit_token,
            )
            .map_err(|_| RUNTIME_ERROR)?;
    }
    let (tx, rx) = mpsc::sync_channel(1);
    let controller_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |status, controller| {
            let _ = tx.send(status.ok().and(controller));
            Ok(())
        },
    ));
    let environment10 = environment
        .cast::<ICoreWebView2Environment10>()
        .map_err(|_| RUNTIME_ERROR)?;
    unsafe {
        let options = environment10
            .CreateCoreWebView2ControllerOptions()
            .map_err(|_| RUNTIME_ERROR)?;
        options
            .SetIsInPrivateModeEnabled(true)
            .map_err(|_| RUNTIME_ERROR)?;
        environment10
            .CreateCoreWebView2ControllerWithOptions(window.0, &options, &controller_handler)
            .map_err(|_| RUNTIME_ERROR)?;
    }
    let controller = Controller(
        receive(&rx, deadline).flatten().ok_or(RUNTIME_ERROR)?,
        browser_exited,
    );
    let view = unsafe {
        controller
            .0
            .SetBounds(RECT {
                left: 0,
                top: 0,
                right: 1100,
                bottom: 800,
            })
            .map_err(|_| RUNTIME_ERROR)?;
        controller.0.SetIsVisible(true).map_err(|_| RUNTIME_ERROR)?;
        controller.0.CoreWebView2().map_err(|_| RUNTIME_ERROR)?
    };
    let navigation_blocked = Rc::new(Cell::new(false));
    configure(&view, target, navigation_blocked.clone()).map_err(|_| RUNTIME_ERROR)?;
    let url = CoTaskMemPWSTR::from(target.url.as_str());
    unsafe {
        view.Navigate(*url.as_ref().as_pcwstr())
            .map_err(|_| PAGE_ERROR)?;
    }

    let identity = serde_json::to_string(&target.identity).map_err(|_| PAGE_ERROR)?;
    let script = CoTaskMemPWSTR::from(
        format!(
            "(() => {{const expectedIdentity = {identity}; return {};}})()",
            include_str!("vk_playlist.js")
        )
        .as_str(),
    );
    let mut best = None::<super::Metadata>;
    let mut last_improvement = Instant::now();
    while Instant::now() < deadline && !navigation_blocked.get() {
        let mut source = PWSTR::null();
        unsafe {
            view.Source(&mut source).map_err(|_| PAGE_ERROR)?;
        }
        let source = CoTaskMemPWSTR::from(source).to_string();
        if allowed_page(target, &source) {
            let (tx, rx) = mpsc::sync_channel(1);
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |status, json| {
                let _ = tx.send(status.ok().map(|_| json));
                Ok(())
            }));
            unsafe {
                view.ExecuteScript(*script.as_ref().as_pcwstr(), &handler)
                    .map_err(|_| PAGE_ERROR)?;
            }
            if let Some(json) = receive(&rx, deadline).flatten()
                && json.len() <= 1_000_000
                && let Ok(value) = serde_json::from_str::<Value>(&json)
                && let Ok(snapshot) = parse_snapshot(target, value)
            {
                let (_, entries, _, visible) = &snapshot;
                if best
                    .as_ref()
                    .is_none_or(|old| (*visible, entries.len()) > (old.3, old.1.len()))
                {
                    last_improvement = Instant::now();
                    best = Some(snapshot);
                }
                if let Some((_, entries, total, visible)) = &best
                    && (*visible == (*total).min(MAX_ROWS) && entries.len() == *visible
                        || last_improvement.elapsed() >= Duration::from_secs(4))
                {
                    break;
                }
            }
        }
        pump_for(Duration::from_millis(250));
    }
    if navigation_blocked.get() {
        return Err(PAGE_ERROR.into());
    }
    best.ok_or_else(|| PAGE_ERROR.into())
}

fn allowed_page(target: &Target, url: &str) -> bool {
    parse_link(url).is_ok_and(|parsed| parsed.identity == target.identity)
}

fn configure(
    view: &ICoreWebView2,
    target: &Target,
    blocked: Rc<Cell<bool>>,
) -> windows::core::Result<()> {
    let mut token = 0;
    let identity = target.identity.clone();
    unsafe {
        let settings = view.Settings()?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        view.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;
        view.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    if !parse_link(&CoTaskMemPWSTR::from(uri).to_string())
                        .is_ok_and(|parsed| parsed.identity == identity)
                    {
                        blocked.set(true);
                        args.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        view.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        view.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

fn receive<T>(rx: &mpsc::Receiver<T>, deadline: Instant) -> Option<T> {
    loop {
        match rx.try_recv() {
            Ok(value) => return Some(value),
            Err(mpsc::TryRecvError::Disconnected) => return None,
            Err(mpsc::TryRecvError::Empty) if Instant::now() >= deadline => return None,
            Err(mpsc::TryRecvError::Empty) => pump_for(Duration::from_millis(15)),
        }
    }
}

fn pump_for(duration: Duration) {
    let deadline = Instant::now() + duration;
    loop {
        let mut message = MSG::default();
        unsafe {
            while Instant::now() < deadline
                && PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool()
            {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

struct Apartment;
impl Apartment {
    fn enter() -> Result<Self, String> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|_| RUNTIME_ERROR)?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

struct Window(HWND);
impl Window {
    fn create() -> Result<Self, String> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                1100,
                800,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|_| RUNTIME_ERROR)?;
        Ok(Self(hwnd))
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

struct Controller(ICoreWebView2Controller, Rc<Cell<bool>>);
impl Drop for Controller {
    fn drop(&mut self) {
        let _ = unsafe { self.0.Close() };
        // Profile files can stay locked until WebView2's browser process exits.
        let deadline = Instant::now() + Duration::from_secs(3);
        while !self.1.get() && Instant::now() < deadline {
            pump_for(Duration::from_millis(25));
        }
    }
}
