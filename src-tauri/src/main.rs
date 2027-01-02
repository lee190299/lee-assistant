#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod settings;
mod shell;

use base64::Engine;
use oi_core::{ears::Ears, home::Home, local, mind::{self, EngineMind, Mind, MindBrain}, voice::{self, LeeVoice, Vieneu, Voice, VoiceInfo, VoiceState}, platform::{self, Platform}, screen::{Desktop, Screen}, session::{self, Confirmations, Input, SessionConfig, UiEvent, Wake}, sight::{self, GeminiBrain}, tools::Toolbox};
use settings::Settings;
use std::{path::PathBuf, sync::{atomic::{AtomicBool, AtomicU64, Ordering}, Arc, Mutex}, time::Duration};
use tauri::{ipc::Channel, path::BaseDirectory, menu::{Menu, MenuItem}, tray::TrayIconBuilder, AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const HOTKEY: &str = "Alt+Shift+Space";

struct Running {
    id: u64,
    input: mpsc::Sender<Input>,
    confirms: Arc<Confirmations>,
    stop: CancellationToken,
    /// Đang chờ gọi "Hi Lee".
    asleep: Arc<AtomicBool>,
}

struct AppState {
    platform: Arc<dyn Platform>,
    screen: Arc<Desktop>,
    running: Mutex<Option<Running>>,
    next: AtomicU64,
    hotkey_ok: Mutex<bool>,
    /// Nạp một lần, giữ lại cho các lần nghe sau.
    ears: tokio::sync::OnceCell<Ears>,
    vieneu: std::sync::OnceLock<Arc<Vieneu>>,
}

impl AppState {
    fn new(app: AppHandle) -> Self {
        Self {
            platform: platform::current(),
            screen: Arc::new(Desktop::new(Arc::new(shell::Window::new(app)))),
            running: Mutex::default(),
            next: AtomicU64::default(),
            hotkey_ok: Mutex::default(),
            ears: tokio::sync::OnceCell::new(),
            vieneu: std::sync::OnceLock::new(),
        }
    }
    fn tools(&self) -> Toolbox {
        Toolbox::new(self.platform.clone(), self.screen.clone())
    }
    fn vieneu(&self, app: &AppHandle) -> Result<Arc<Vieneu>, String> {
        let home = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("voice");
        Ok(self.vieneu.get_or_init(|| Vieneu::new(home)).clone())
    }
    async fn ears(&self, app: &AppHandle) -> Result<Ears, String> {
        self.ears.get_or_try_init(|| async {
            let dir = app.path().resolve("models", BaseDirectory::Resource).map_err(|e| e.to_string())?;
            tauri::async_runtime::spawn_blocking(move || Ears::load(&dir)).await.map_err(|e| e.to_string())?
        }).await.cloned()
    }
    /// Gọi dậy nếu đang chờ.
    fn nudge(&self) -> bool {
        self.running.lock().unwrap().as_ref()
            .is_some_and(|r| r.asleep.load(Ordering::Relaxed) && r.input.try_send(Input::Wake).is_ok())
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
    vision_models: &'static [&'static str],
    has_key: bool,
    /// Đã lưu mã truy cập Home Assistant.
    has_home: bool,
    key_error: Option<String>,
    hotkey_ok: bool,
    platform: &'static str,
    supported: bool,
    screen_access: bool,
    sight_access: bool,
    version: &'static str,
    os_version: String,
    /// macOS 27.3 trở lên: phải tự thêm app vào danh sách.
    manual_access: bool,
}

fn config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_config_dir().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_info(app: AppHandle, state: State<AppState>) -> Result<Info, String> {
    let settings = settings::load(&config_dir(&app)?);
    let provider = settings.provider.as_str();
    let key = if provider == settings::GEMINI || mind::needs_key(provider) { settings::api_key(provider) } else { Ok(None) };
    let tools = state.tools();
    // Chỉ hỏi Keychain khi có dùng tới, kẻo macOS hiện thêm hộp xin phép.
    let has_home = !settings.home_url.is_empty() && matches!(settings::api_key(settings::HOME), Ok(Some(_)));
    Ok(Info {
        has_home,
        settings,
        models: settings::MODELS,
        vision_models: settings::VISION_MODELS,
        has_key: matches!(key, Ok(Some(_))),
        key_error: key.err(),
        hotkey_ok: *state.hotkey_ok.lock().unwrap(),
        platform: tools.platform_name(),
        supported: !tools.declarations().is_empty(),
        screen_access: state.screen.has_access(),
        sight_access: state.screen.has_sight(),
        version: env!("CARGO_PKG_VERSION"),
        os_version: format!("{}.{}", macos_version().0, macos_version().1),
        manual_access: macos_version() >= (27, 3),
    })
}

/// Phiên bản macOS, ví dụ (27, 3). Hệ điều hành khác trả (0, 0).
fn macos_version() -> (u32, u32) {
    static VERSION: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    *VERSION.get_or_init(|| {
        if !cfg!(target_os = "macos") {
            return (0, 0);
        }
        let out = std::process::Command::new("/usr/bin/sw_vers").arg("-productVersion").output();
        parse_version(&out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default())
    })
}

fn parse_version(text: &str) -> (u32, u32) {
    let mut parts = text.trim().split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// `kind`: "control" là quyền Trợ năng, "sight" là quyền Ghi màn hình.
/// Từ macOS 27.3, lời xin quyền Trợ năng không còn hiện hộp thoại, nên luôn mở thẳng trang cài đặt.
#[tauri::command]
fn request_access(state: State<AppState>, kind: &str) -> Result<(), String> {
    let pane = if kind == "sight" {
        state.screen.request_sight();
        "Privacy_ScreenCapture"
    } else {
        state.screen.request_access();
        "Privacy_Accessibility"
    };
    if cfg!(target_os = "macos") {
        let url = format!("x-apple.systempreferences:com.apple.preference.security?{pane}");
        let opened = std::process::Command::new("/usr/bin/open").arg(url).status();
        if !opened.is_ok_and(|s| s.success()) {
            return Err("Không mở được Cài đặt hệ thống. Hãy mở thủ công, vào Quyền riêng tư & Bảo mật".into());
        }
    }
    Ok(())
}

/// Hiện Lee.app trong Finder để kéo vào danh sách quyền.
#[tauri::command]
fn reveal_app() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).unwrap_or(&exe);
    std::process::Command::new("/usr/bin/open").arg("-R").arg(bundle).status().map(drop).map_err(|e| e.to_string())
}

/// Sau khi build lại, macOS vẫn hiện công tắc bật nhưng quyền thật thuộc về bản cũ.
/// Xoá mục cũ của riêng Lee rồi xin lại.
#[tauri::command]
async fn reset_access(state: State<'_, AppState>, kind: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let service = if kind == "sight" { "ScreenCapture" } else { "Accessibility" };
        let ok = tauri::async_runtime::spawn_blocking(move || {
            std::process::Command::new("/usr/bin/tccutil").args(["reset", service, "vn.oi.assistant"]).status()
        }).await.map_err(|e| e.to_string())?.is_ok_and(|s| s.success());
        if !ok {
            return Err("Không đặt lại được quyền. Hãy xoá Lee khỏi danh sách bằng nút trừ rồi thêm lại".into());
        }
    }
    request_access(state, &kind)
}

#[tauri::command]
fn restart(app: AppHandle) {
    app.restart();
}

#[tauri::command]
async fn copy_text(text: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || oi_core::screen::copy_text(&text)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    settings::save(&config_dir(&app)?, &settings)
}

#[tauri::command]
fn save_api_key(provider: String, key: String) -> Result<(), String> {
    settings::set_api_key(&provider, &key)
}

fn open_mind(s: &Settings, typed_key: Option<String>) -> Result<Arc<EngineMind>, String> {
    let key = match typed_key.filter(|k| !k.trim().is_empty()) {
        Some(key) => key,
        None if mind::needs_key(&s.provider) => settings::api_key(&s.provider)?.unwrap_or_default(),
        None => String::new(),
    };
    EngineMind::new(&s.provider, &s.provider_model, &s.base_url, &key).map(Arc::new)
}

#[tauri::command]
async fn list_providers(live: bool) -> Vec<mind::Provider> {
    mind::providers(live).await
}

fn open_home(url: &str, typed: &str) -> Result<Option<Arc<Home>>, String> {
    if url.trim().is_empty() {
        return Ok(None);
    }
    let token = if typed.trim().is_empty() { settings::api_key(settings::HOME)?.unwrap_or_default() } else { typed.into() };
    Home::new(url, &token).map(|h| Some(Arc::new(h)))
}

/// Nối thử Home Assistant với những gì đang hiện trên màn hình.
#[tauri::command]
async fn test_home(url: String, token: String) -> Result<String, String> {
    let home = open_home(&url, &token)?.ok_or("Chưa nhập địa chỉ")?;
    let found = home.refresh().await?;
    let rooms: std::collections::HashSet<&str> = found.iter().map(|d| d.area.as_str()).filter(|a| !a.is_empty()).collect();
    let names: Vec<&str> = found.iter().take(4).map(|d| d.name.as_str()).collect();
    Ok(match found.len() {
        0 => "Nối được, nhưng chưa thấy thiết bị nào điều khiển được.".into(),
        n => format!("Nối được. Thấy {n} thiết bị trong {} phòng: {}…", rooms.len(), names.join(", ")),
    })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VoiceList {
    voices: Vec<VoiceInfo>,
    model: VoiceState,
}

#[tauri::command]
fn list_voices(app: AppHandle, state: State<AppState>) -> Result<VoiceList, String> {
    let vieneu = state.vieneu(&app)?;
    Ok(VoiceList { voices: vieneu.voices()?, model: vieneu.state() })
}

#[derive(serde::Serialize)]
struct Sample {
    data: String,
    rate: u32,
}

/// Nghe thử một giọng; chưa có model thì tải trước.
#[tauri::command]
async fn try_voice(app: AppHandle, name: String) -> Result<Sample, String> {
    let vieneu = app.state::<AppState>().vieneu(&app)?;
    if name != voice::SYSTEM {
        vieneu.fetch().await;
        match vieneu.state() {
            VoiceState::Ready => {}
            VoiceState::Failed { why } => return Err(format!("Chưa dùng được giọng VieNeu: {why}")),
            _ => return Err("Đang tải giọng đọc, chờ chút nhé.".into()),
        }
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    LeeVoice { vieneu, name }.speak("Chào bạn, mình là Lee. Mình giúp gì được cho bạn?", tx).await;
    let mut sample = Sample { data: String::new(), rate: 0 };
    let mut pcm = Vec::new();
    while let Some(sound) = rx.recv().await {
        sample.rate = sound.rate;
        pcm.extend(sound.pcm);
    }
    if pcm.is_empty() {
        return Err("Máy chưa có giọng tiếng Việt này.".into());
    }
    sample.data = base64::engine::general_purpose::STANDARD.encode(pcm);
    Ok(sample)
}

/// Hỏi thử một câu với đúng lựa chọn đang hiện trên màn hình, kể cả khi chưa lưu.
#[tauri::command]
async fn test_provider(settings: Settings, key: String) -> Result<String, String> {
    let mind = open_mind(&settings, Some(key))?;
    mind.warm("Đây là lần thử kết nối.").await;
    let started = std::time::Instant::now();
    let reply = mind.turn("Đây là lần thử kết nối.", "Chỉ trả về đúng: {\"say\":\"ok\"}", None, true).await;
    mind.close().await;
    reply.map(|_| format!("Dùng được. Trả lời sau {:.1} giây.", started.elapsed().as_secs_f32()))
}

#[tauri::command]
fn start_session(app: AppHandle, state: State<AppState>, events: Channel<UiEvent>, asleep: bool) -> Result<(), String> {
    let saved = settings::load(&config_dir(&app)?);
    let local_ears = saved.hears_locally();
    let other = saved.provider != settings::GEMINI;
    let api_key = match settings::api_key(settings::GEMINI) {
        _ if other => String::new(),
        Ok(Some(key)) => key,
        _ if local_ears => String::new(), // lệnh ngắn vẫn chạy được
        Ok(None) => return Err("Chưa có API key Gemini. Hãy nhập trong Cài đặt.".into()),
        Err(e) => return Err(e),
    };
    // Trò chuyện và chơi game dùng hai kết nối riêng để không lẫn trí nhớ. CLI chỉ khởi động khi được gọi.
    let vieneu = state.vieneu(&app)?;
    if other && saved.voice != voice::SYSTEM {
        let vieneu = vieneu.clone();
        tauri::async_runtime::spawn(async move {
            vieneu.fetch().await;
            vieneu.warm();
        });
    }
    let minds = if other { Some((open_mind(&saved, None)?, open_mind(&saved, None)?)) } else { None };
    #[allow(unused_mut)]
    let mut endpoint = session::LIVE_URL.to_string();
    #[cfg(debug_assertions)] // chỉ để thử với máy chủ giả
    if let Ok(url) = std::env::var("OI_LIVE_URL") {
        endpoint = url;
    }
    let brain: Arc<dyn sight::Brain> = match &minds {
        Some((_, eyes)) => Arc::new(MindBrain::new(eyes.clone())),
        None => Arc::new(GeminiBrain::new(sight::API, api_key.clone(), saved.vision_model)),
    };
    let cfg = SessionConfig {
        endpoint,
        api_key,
        model: saved.model,
        now: || chrono::Local::now().format("%H:%M, ngày %d/%m/%Y").to_string(),
        idle_after: Duration::from_secs(60),
        confirm_within: Duration::from_secs(30),
        heard_locally: local_ears,
        wake: saved.wake.then(|| Wake { learned: saved.wake_names, attention: Duration::from_secs(20), asleep }),
        mind: minds.as_ref().map(|(talk, _)| talk.clone() as Arc<dyn Mind>),
        voice: Arc::new(LeeVoice { vieneu, name: saved.voice }),
    };
    let (input, input_rx) = mpsc::channel(128);
    let confirms = Arc::new(Confirmations::default());
    let stop = CancellationToken::new();
    let dozing = Arc::new(AtomicBool::new(asleep && local_ears));
    let id = state.next.fetch_add(1, Ordering::Relaxed);
    state.stop();
    *state.running.lock().unwrap() = Some(Running { id, input, confirms: confirms.clone(), stop: stop.clone(), asleep: dozing.clone() });

    let handle = app.clone();
    let peeking = AtomicBool::new(false); // cửa sổ vốn ẩn, chỉ hiện ra vì được gọi
    let ui: session::Ui = Arc::new(move |event| {
        match event {
            UiEvent::Woke | UiEvent::Listening => dozing.store(false, Ordering::Relaxed),
            UiEvent::Standby => dozing.store(true, Ordering::Relaxed),
            _ => {}
        }
        if event == UiEvent::Woke && peek(&handle) {
            peeking.store(true, Ordering::Relaxed);
        }
        if event == UiEvent::Standby && peeking.swap(false, Ordering::Relaxed) {
            if let Some(w) = handle.get_webview_window("main") {
                let _ = w.hide();
            }
        }
        let _ = events.send(event);
    });
    // Thiếu mã truy cập thì Lee vẫn chạy, chỉ không có phần thiết bị.
    let tools = state.tools().with_brain(brain).with_home(open_home(&saved.home_url, "").unwrap_or_default());
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        if local_ears {
            ui(UiEvent::Connecting);
            match state.ears(&app).await {
                Ok(ears) => local::run_with_ears(cfg, tools, ui, input_rx, confirms, stop, ears).await,
                Err(e) => ui(UiEvent::Ended { reason: Some(e), error: true }),
            }
        } else {
            session::run(cfg, tools, ui, input_rx, confirms, stop).await;
        }
        if let Some((talk, eyes)) = minds {
            talk.close().await;
            eyes.close().await;
        }
        let mut running = state.running.lock().unwrap();
        if running.as_ref().is_some_and(|r| r.id == id) {
            *running = None;
        }
    });
    Ok(())
}

/// Bấm nút tròn khi đang chờ gọi.
#[tauri::command]
fn wake_up(state: State<AppState>) {
    state.nudge();
}

/// Bật, tắt việc luôn chờ gọi "Hi Lee".
#[tauri::command]
fn set_wake(app: AppHandle, on: bool) -> Result<(), String> {
    let dir = config_dir(&app)?;
    settings::save(&dir, &Settings { wake: on, ..settings::load(&dir) })
}

/// Nhớ thêm một cách máy chép lời gọi của người dùng.
#[tauri::command]
fn learn_wake(app: AppHandle, heard: String) -> Result<(), String> {
    let name = oi_core::wake::lesson(&heard).ok_or("Lời gọi cần từ 2 đến 4 tiếng")?;
    let dir = config_dir(&app)?;
    let mut saved = settings::load(&dir);
    if !saved.wake_names.contains(&name) {
        saved.wake_names.push(name);
        if saved.wake_names.len() > 12 {
            saved.wake_names.remove(0);
        }
    }
    settings::save(&dir, &saved)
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

/// Hiện cửa sổ đang ẩn khi được gọi bằng giọng, không giành bàn phím. Trả `true` nếu vừa hiện.
fn peek(app: &AppHandle) -> bool {
    let Some(w) = app.get_webview_window("main") else { return false };
    if w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false) {
        return false;
    }
    app.state::<AppState>().screen.remember_front();
    let _ = w.show();
    let _ = w.unminimize();
    true
}

/// Đánh thức bằng phím tắt.
fn wake(app: &AppHandle) {
    app.state::<AppState>().screen.remember_front();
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
                    // Đang chờ gọi thì phím tắt là một cách gọi.
                    if event.state() == ShortcutState::Pressed && (app.state::<AppState>().nudge() || !app.state::<AppState>().stop()) {
                        wake(app);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            get_info, reveal_app, request_access, reset_access, restart, copy_text, save_settings, save_api_key, list_providers, test_provider, list_voices, try_voice, test_home, start_session, wake_up, set_wake, learn_wake, stop_session, send_audio, send_text, answer_confirm
        ])
        .setup(|app| {
            app.manage(AppState::new(app.handle().clone()));
            let ok = app.global_shortcut().register(HOTKEY).is_ok();
            *app.state::<AppState>().hotkey_ok.lock().unwrap() = ok;

            let open = MenuItem::with_id(app, "open", "Mở Lee", true, None::<&str>)?;
            let pause = MenuItem::with_id(app, "wake", "Bật/tắt chờ gọi “Hi Lee”", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Thoát", true, None::<&str>)?;
            TrayIconBuilder::new()
                .icon_templated(tauri::include_image!("icons/tray.png"))
                .tooltip("Lee")
                .menu(&Menu::with_items(app, &[&open, &pause, &quit])?)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show(app),
                    "wake" => { let _ = app.emit("toggle-wake", ()); }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                // Đóng cửa sổ là dừng nghe. Chỉ khi người dùng đã bật chờ gọi thì giao diện mới mở lại phiên chờ,
                // và phiên đó chỉ nhận đúng lời gọi.
                if let Some(state) = window.try_state::<AppState>() {
                    state.stop();
                }
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("không khởi động được Lee")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show(_app);
            }
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn compares_macos_versions() {
        assert!(super::parse_version("27.3.1\n") >= (27, 3));
        assert!(super::parse_version("27.2") < (27, 3) && super::parse_version("26.10") < (27, 3));
        assert!(super::parse_version("28.0") >= (27, 3));
        assert_eq!(super::parse_version(""), (0, 0));
    }
}
