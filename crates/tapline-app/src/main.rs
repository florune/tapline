#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod assets;
mod i18n;
mod state;
mod theme;
mod ui_chrome;
mod ui_drawers;
mod ui_inspector;
mod ui_mobile;
mod ui_sidebar;
mod ui_status;
mod ui_table;

use std::path::PathBuf;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use tapline_win::run_watchdog_main;

use crate::app::TaplineApp;
use crate::assets::TaplineAssets;
use crate::state::BackendState;

fn main() {
    // Fast-path: crash-proof Windows system proxy Watchdog child process.
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 5 && args[1] == "--watchdog" {
        if let Ok(parent_pid) = args[2].parse::<u32>() {
            let backup_path = PathBuf::from(&args[3]);
            let sentinel_path = PathBuf::from(&args[4]);
            run_watchdog_main(parent_pid, &backup_path, &sentinel_path);
        }
        return;
    }

    let _ = tracing_subscriber::fmt()
        .with_env_filter("tapline=info,warn")
        .try_init();

    let backend = match BackendState::bootstrap() {
        Ok(b) => b,
        Err(err) => {
            let msg = format!("Tapline 启动初始化失败 / Failed to initialize Tapline:\n\n{err:#}");
            eprintln!("{msg}");
            show_fatal_dialog("Tapline 启动失败", &msg);
            return;
        }
    };

    let initial_appearance = backend.proxy_state.config.read().appearance.clone();

    let backend_for_close = backend.clone();
    gpui_kit::application()
        .with_assets(TaplineAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            app::bind_keys(cx);
            theme::apply_appearance(&initial_appearance, None, cx);

            let close_backend = backend_for_close.clone();
            cx.on_window_closed(move |cx, _| {
                if cx.windows().is_empty() {
                    close_backend.shutdown_cleanly();
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1420.0), px(880.0)),
                    cx,
                ))),
                window_min_size: Some(size(px(960.0), px(620.0))),
                ..TitleBar::window_options()
            };

            let app_backend = backend.clone();
            let app_appearance = initial_appearance.clone();
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("Tapline");
                theme::apply_appearance(&app_appearance, Some(window), cx);
                cx.new(|cx| TaplineApp::new(app_backend.clone(), app_appearance.clone(), window, cx))
            });
            if let Err(err) = opened {
                let msg = format!("无法打开 Tapline 窗口 / Failed to open window:\n\n{err:#}");
                eprintln!("{msg}");
                show_fatal_dialog("Tapline 窗口错误", &msg);
                backend.shutdown_cleanly();
                cx.quit();
                return;
            }
            cx.activate(true);
        });
}

#[cfg(windows)]
fn show_fatal_dialog(title: &str, message: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::PCWSTR;

    let to_wide = |s: &str| -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    };
    let w_title = to_wide(title);
    let w_msg = to_wide(message);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(w_msg.as_ptr()),
            PCWSTR(w_title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
fn show_fatal_dialog(_title: &str, _message: &str) {}
