#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod settings;

use oi_core::{platform::{self, Platform}, screen::{Desktop, Screen}, session::{self, Confirmations, Input, SessionConfig, UiEvent}, tools::Toolbox};
use settings::Settings;
use std::{path::PathBuf, sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex}, time::Duration};
use tauri::{ipc::Channel, menu::{Menu, MenuItem}, tray::TrayIconBuilder, AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const HOTKEY: &str = "Alt+Shift+Space";

struct Running {
    id: u64,
    input: mpsc::Sender<Input>,
    confirms: Arc<Confirmations>,
    stop: CancellationToken,
}

struct AppState {
    platform: Arc<dyn Platform>,
    screen: Arc<Desktop>,
    running: Mutex<Option<Running>>,
    next: AtomicU64,
    hotkey_ok: Mutex<bool>,
}

impl AppState {
    fn new() -> Self {
        Self {
            platform: platform::current(),
            screen: Arc::new(Desktop::default()),
            running: Mutex::default(),
            next: AtomicU64::default(),
            hotkey_ok: Mutex::default(),
        }
    }
    fn tools(&self) -> Toolbox {
        Toolbox::new(self.platform.clone(), self.screen.clone())
    }
    fn stop(&self) -> bool {
        self.running.lock().unwrap().take().map(|r| r.stop.cancel()).is_some()
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    settings: Settings,
    models: &'static [&'static str],
    has_key: bool,
    key_error: Option<String>,
    hotkey_ok: bool,
    platform: &'static str,
    supported: bool,
    screen_access: bool,
}

fn config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_config_dir().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_info(app: AppHandle, state: State<AppState>) -> Result<Info, String> {
    let key = settings::api_key();
    let tools = state.tools();
    Ok(Info {
        settings: settings::load(&config_dir(&app)?),
        models: settings::MODELS,
        has_key: matches!(key, Ok(Some(_))),
        key_error: key.err(),
        hotkey_ok: *state.hotkey_ok.lock().unwrap(),
        platform: tools.platform_name(),
        supported: !tools.declarations().is_empty(),
        screen_access: state.screen.has_access(),
    })
}

#[tauri::command]
fn request_screen_access(state: State<AppState>) {
    state.screen.request_access();
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    settings::save(&config_dir(&app)?, &settings)
}

#[tauri::command]
fn save_api_key(key: String) -> Result<(), String> {
    settings::set_api_key(&key)
}

#[tauri::command]
fn start_session(app: AppHandle, state: State<AppState>, events: Channel<UiEvent>) -> Result<(), String> {
    let api_key = settings::api_key()?.ok_or("Chưa có API key Gemini. Hãy nhập trong Cài đặt.")?;
    let saved = settings::load(&config_dir(&app)?);
    #[allow(unused_mut)]
    let mut endpoint = session::LIVE_URL.to_string();
    #[cfg(debug_assertions)] // chỉ để thử với máy chủ giả
    if let Ok(url) = std::env::var("OI_LIVE_URL") {
        endpoint = url;
    }
    let cfg = SessionConfig {
        endpoint,
        api_key,
        model: saved.model,
        now: chrono::Local::now().format("%H:%M, ngày %d/%m/%Y").to_string(),
        idle_after: Duration::from_secs(60),
        confirm_within: Duration::from_secs(30),
    };
    let (input, input_rx) = mpsc::channel(128);
    let confirms = Arc::new(Confirmations::default());
    let stop = CancellationToken::new();
    let id = state.next.fetch_add(1, Ordering::Relaxed);
    state.stop();
    *state.running.lock().unwrap() = Some(Running { id, input, confirms: confirms.clone(), stop: stop.clone() });

    let ui: session::Ui = Arc::new(move |event| {
        let _ = events.send(event);
    });
    let tools = state.tools();
    tauri::async_runtime::spawn(async move {
        session::run(cfg, tools, ui, input_rx, confirms, stop).await;
        let state = app.state::<AppState>();
        let mut running = state.running.lock().unwrap();
        if running.as_ref().is_some_and(|r| r.id == id) {
            *running = None;
        }
    });
    Ok(())
}

#[tauri::command]
fn stop_session(state: State<AppState>) {
    state.stop();
}

#[tauri::command]
fn send_audio(state: State<AppState>, data: String) {
    if let Some(r) = &*state.running.lock().unwrap() {
        // Mạng nghẽn thì bỏ bớt tiếng thay vì dồn trễ.
        let _ = r.input.try_send(Input::Audio(data));
    }
}

#[tauri::command]
fn send_text(state: State<AppState>, text: String) -> Result<(), String> {
    match &*state.running.lock().unwrap() {
        Some(r) => r.input.try_send(Input::Text(text)).map_err(|_| "Đang bận, hãy thử lại".into()),
        None => Err("Chưa bắt đầu phiên".into()),
    }
}

#[tauri::command]
fn answer_confirm(state: State<AppState>, id: u64, allow: bool) {
    if let Some(r) = &*state.running.lock().unwrap() {
        r.confirms.answer(id, allow);
    }
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Đánh thức. Bước 3 sẽ gọi cùng hàm này khi nghe thấy từ khoá.
fn wake(app: &AppHandle) {
    show(app);
    let _ = app.emit("wake", ());
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    // Đang chạy thì phím tắt dừng ngay trong lõi, kể cả khi giao diện bị treo.
                    if event.state() == ShortcutState::Pressed && !app.state::<AppState>().stop() {
                        wake(app);
                    }
                })
                .build(),
        )
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            get_info, request_screen_access, save_settings, save_api_key, start_session, stop_session, send_audio, send_text, answer_confirm
        ])
        .setup(|app| {
            let ok = app.global_shortcut().register(HOTKEY).is_ok();
            *app.state::<AppState>().hotkey_ok.lock().unwrap() = ok;

            let open = MenuItem::with_id(app, "open", "Mở Ơi", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Thoát", true, None::<&str>)?;
            TrayIconBuilder::new()
                .icon_templated(tauri::include_image!("icons/tray.png"))
                .tooltip("Ơi")
                .menu(&Menu::with_items(app, &[&open, &quit])?)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                window.state::<AppState>().stop(); // không bao giờ nghe khi đã đóng cửa sổ
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("không khởi động được Ơi")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show(_app);
            }
        });
}
