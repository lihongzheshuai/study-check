use std::path::PathBuf;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Icon, Theme, Window, WindowBuilder};
use tokio::sync::oneshot;
use wry::{WebContext, WebView, WebViewBuilder};

pub const APP_WINDOW_TITLE: &str = "知识点复习清单";
const ICON_64_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

struct DesktopResources {
    // 必须先于 window 声明，确保退出时先销毁 WebView2 再释放窗口
    webview: Option<WebView>,
    window: Option<Window>,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl DesktopResources {
    fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        self.webview = None;
        self.window = None;
    }
}

pub fn run_desktop_window(
    url: String,
    webview_data_dir: PathBuf,
    shutdown_tx: oneshot::Sender<()>,
) -> Result<(), String> {
    let mut event_loop = EventLoop::new();

    let mut builder = WindowBuilder::new()
        .with_title(APP_WINDOW_TITLE)
        .with_theme(Some(Theme::Light))
        .with_inner_size(LogicalSize::new(1180.0, 800.0))
        .with_min_inner_size(LogicalSize::new(720.0, 520.0));

    if let Ok(icon) = Icon::from_rgba(ICON_64_RGBA.to_vec(), 64, 64) {
        builder = builder.with_window_icon(Some(icon));
    }

    let window = builder
        .build(&event_loop)
        .map_err(|e| format!("创建桌面窗口失败: {e}"))?;

    let _ = std::fs::create_dir_all(&webview_data_dir);
    let mut web_context = WebContext::new(Some(webview_data_dir));

    let allowed_origin = url.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&url)
        .with_clipboard(true)
        .with_devtools(cfg!(debug_assertions))
        .with_navigation_handler(move |target| {
            if target.starts_with(&allowed_origin)
                || target.starts_with("blob:")
                || target.starts_with("data:")
            {
                true
            } else {
                if target.starts_with("https://") || target.starts_with("http://") {
                    let _ = open::that(&target);
                }
                false
            }
        })
        .with_download_completed_handler(|_url, path, success| {
            if success {
                if let Some(p) = path {
                    #[cfg(target_os = "windows")]
                    {
                        let _ = std::process::Command::new("explorer.exe")
                            .arg("/select,")
                            .arg(&p)
                            .spawn();
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        if let Some(parent) = p.parent() {
                            let _ = open::that(parent);
                        }
                    }
                }
            }
        })
        .build(&window)
        .map_err(|e| format!("初始化 WebView2 失败（请确认已安装 Microsoft Edge WebView2）: {e}"))?;

    let mut res = DesktopResources {
        webview: Some(webview),
        window: Some(window),
        shutdown_tx: Some(shutdown_tx),
    };

    event_loop.run_return(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            res.shutdown();
            *control_flow = ControlFlow::Exit;
        }
    });

    Ok(())
}

/// 若已存在运行中的实例，则唤醒并置顶其窗口，返回 true 表示已交由旧实例处理。
#[cfg(windows)]
pub fn try_focus_existing_instance() -> Option<SingleInstanceGuard> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let mutex_name: Vec<u16> = "Local\\StudyCheckDesktopAppMutex\0".encode_utf16().collect();
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())) }.ok()?;

    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(handle);
            let title: Vec<u16> = format!("{APP_WINDOW_TITLE}\0").encode_utf16().collect();
            if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
                if !hwnd.0.is_null() {
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    } else {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
        return None;
    }

    Some(SingleInstanceGuard(handle))
}

#[cfg(windows)]
pub struct SingleInstanceGuard(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(not(windows))]
pub struct SingleInstanceGuard;

#[cfg(not(windows))]
pub fn try_focus_existing_instance() -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}
