#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod db;
mod desktop;

use crate::api::{build_router, AppState};
use crate::db::Db;
use std::net::SocketAddr;
use std::path::PathBuf;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

struct CliArgs {
    host: String,
    port: Option<u16>,
    db_path: PathBuf,
    headless: bool,
    no_open: bool,
}

fn webview_data_dir() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local_app_data).join("study-check").join("webview2");
        if std::fs::create_dir_all(&p).is_ok() {
            return p;
        }
    }
    std::env::temp_dir().join("study-check-webview2")
}

/// 智能解析数据库路径：
/// 1. 优先使用 --db 指定路径；
/// 2. 优先使用可执行文件同级的 data/study_check.db（便携/项目根目录部署）；
/// 3. 其次检查当前工作目录下的 data/study_check.db（方便 cargo run / target/release 调试）；
/// 4. 都不存在时在可执行文件同级创建 data/study_check.db。
fn resolve_default_db_path() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    if let Some(ref dir) = exe_dir {
        let candidate = dir.join("data").join("study_check.db");
        if candidate.exists() {
            return candidate;
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        let cwd_candidate = cwd.join("data").join("study_check.db");
        if cwd_candidate.exists() {
            return cwd_candidate;
        }
    }

    if let Some(dir) = exe_dir {
        // 如果是在 target/debug 或 target/release 下开发运行，优先使用仓库根目录 data/
        let is_cargo_target = dir
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n == "target")
            .unwrap_or(false);
        if is_cargo_target {
            if let Some(repo_root) = dir.parent().and_then(|p| p.parent()) {
                return repo_root.join("data").join("study_check.db");
            }
        }
        return dir.join("data").join("study_check.db");
    }

    PathBuf::from("data").join("study_check.db")
}

fn parse_cli() -> CliArgs {
    let mut host = "127.0.0.1".to_string();
    let mut port: Option<u16> = None;
    let mut db_path: Option<PathBuf> = None;
    let mut headless = false;
    let mut no_open = false;

    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--host" if i + 1 < args.len() => {
                host = args[i + 1].clone();
                i += 2;
            }
            "--port" if i + 1 < args.len() => {
                if let Ok(p) = args[i + 1].parse::<u16>() {
                    port = Some(p);
                }
                i += 2;
            }
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--headless" | "--browser" => {
                headless = true;
                i += 1;
            }
            "--no-open" => {
                no_open = true;
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    let resolved_db = db_path.unwrap_or_else(resolve_default_db_path);
    CliArgs {
        host,
        port,
        db_path: resolved_db,
        headless,
        no_open,
    }
}

fn main() {
    let cli = parse_cli();

    // 桌面模式单实例保护：若已打开则直接置顶已有窗口并退出
    let _instance_guard = if !cli.headless {
        match desktop::try_focus_existing_instance() {
            Some(guard) => Some(guard),
            None => return,
        }
    } else {
        None
    };

    let db = match Db::open(&cli.db_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("[ERROR] {e}");
            std::process::exit(1);
        }
    };

    let state = AppState {
        db,
        db_path: cli.db_path.clone(),
    };

    // 无头模式：仅启动本地 HTTP 服务，方便浏览器访问或脚本联调
    if cli.headless {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Tokio runtime 初始化失败");
        rt.block_on(async move {
            let bind_port = cli.port.unwrap_or(8690);
            let addr: SocketAddr = format!("{}:{}", cli.host, bind_port)
                .parse()
                .expect("无效的监听地址");
            let listener = TcpListener::bind(addr)
                .await
                .unwrap_or_else(|e| panic!("端口 {addr} 绑定失败: {e}"));
            let url = format!("http://{addr}");
            println!("[StudyCheck] 本地服务已启动: {url}");
            println!("[StudyCheck] 数据库路径: {}", cli.db_path.display());

            if !cli.no_open {
                let open_url = url.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    let _ = open::that(&open_url);
                });
            }

            let _ = axum::serve(listener, build_router(state))
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await;
        });
        return;
    }

    // 原生桌面窗口模式：后台线程运行 Axum（绑定随机空闲端口避免冲突），主线程运行原生 WebView2 窗口
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<SocketAddr, String>>();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let bind_host = cli.host.clone();
    let bind_port = cli.port.unwrap_or(0);

    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(e) => {
                let _ = ready_tx.send(Err(format!("Tokio 启动失败: {e}")));
                return;
            }
        };
        rt.block_on(async move {
            let addr_str = format!("{bind_host}:{bind_port}");
            let listener = match TcpListener::bind(&addr_str).await {
                Ok(l) => l,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("本地服务绑定失败 ({addr_str}): {e}")));
                    return;
                }
            };
            let local_addr = match listener.local_addr() {
                Ok(a) => a,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("读取端口失败: {e}")));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(local_addr));
            let _ = axum::serve(listener, build_router(state))
                .with_graceful_shutdown(async {
                    let _ = shutdown_rx.await;
                })
                .await;
        });
    });

    let bound_addr = match ready_rx.recv() {
        Ok(Ok(addr)) => addr,
        Ok(Err(e)) => {
            eprintln!("[ERROR] {e}");
            std::process::exit(1);
        }
        Err(_) => {
            eprintln!("[ERROR] 本地服务初始化异常退出");
            std::process::exit(1);
        }
    };

    let url = format!("http://{bound_addr}");
    if let Err(e) = desktop::run_desktop_window(url, webview_data_dir(), shutdown_tx) {
        eprintln!("[ERROR] {e}");
        std::process::exit(1);
    }
}
