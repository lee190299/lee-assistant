//! API key nằm trong kho mật khẩu của hệ điều hành (Keychain); phần còn lại là JSON.
use oi_core::{home::Home, mind, wake};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MODELS: &[&str] = &["gemini-4-live", "gemini-live-1"];
/// Model nhìn ảnh khi chơi game: nhanh trước, kỹ sau.
pub const VISION_MODELS: &[&str] = &["gemini-3.5-flash-lite", "gemini-3.8-flash"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub model: String,
    pub vision_model: String,
    /// Tạm ngắt mic khi trợ lý nói, dành cho loa ngoài bị vọng tiếng.
    pub half_duplex: bool,
    /// Nghe bằng TinyASR trên máy; chỉ câu phức tạp mới gửi chữ cho Gemini.
    pub local_ears: bool,
    /// "gemini" là Gemini Live; còn lại xem `oi_core::mind`.
    pub provider: String,
    pub provider_model: String,
    /// Địa chỉ của API kiểu OpenAI. Bỏ trống là OpenAI.
    pub base_url: String,
    /// Giọng VieNeu-TTS đọc câu trả lời của các model đó, hoặc "system" là giọng macOS.
    pub voice: String,
    /// Luôn chờ gọi "Hi Lee". Tắt sẵn, vì mic phải mở suốt.
    pub wake: bool,
    /// Cách máy chép lời gọi của riêng người dùng, do họ dạy.
    pub wake_names: Vec<String>,
    /// Địa chỉ Home Assistant. Trống là chưa nối. Mã truy cập nằm trong Keychain.
    pub home_url: String,
}

impl Settings {
    /// Model khác chỉ nhận chữ, nên máy phải tự nghe.
    pub fn hears_locally(&self) -> bool {
        self.wake || self.local_ears || self.provider != GEMINI
    }
}

pub const GEMINI: &str = "gemini";
/// Tên mục giữ mã truy cập Home Assistant trong Keychain.
pub const HOME: &str = "home-assistant";

impl Default for Settings {
    fn default() -> Self {
        Self { model: MODELS[0].into(), vision_model: VISION_MODELS[0].into(), half_duplex: false, local_ears: true, provider: GEMINI.into(), provider_model: String::new(), base_url: String::new(), voice: "hai_dang".into(), wake: false, wake_names: Vec::new(), home_url: String::new() }
    }
}

fn known(s: &Settings) -> bool {
    MODELS.contains(&s.model.as_str()) && VISION_MODELS.contains(&s.vision_model.as_str())
        && (s.provider == GEMINI || mind::known(&s.provider))
}

pub fn load(dir: &Path) -> Settings {
    let saved: Option<Settings> = std::fs::read(dir.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    saved.filter(known).unwrap_or_default()
}

pub fn save(dir: &Path, settings: &Settings) -> Result<(), String> {
    if !known(settings) {
        return Err("Model không được hỗ trợ".into());
    }
    let model = settings.provider_model.trim();
    if model.len() > 120 || model.starts_with('-') || model.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Tên model không đúng dạng".into());
    }
    mind::check_base_url(&settings.base_url)?;
    if settings.voice.len() > 40 || !settings.voice.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Giọng đọc không đúng".into());
    }
    if !settings.home_url.trim().is_empty() {
        Home::new(&settings.home_url, "kiểm tra địa chỉ")?;
    }
    if settings.wake_names.len() > 12 || settings.wake_names.iter().any(|n| wake::lesson(n).as_ref() != Some(n)) {
        return Err("Lời gọi đã dạy không đúng dạng".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("settings.json"), json).map_err(|e| e.to_string())
}

fn entry(provider: &str) -> Result<keyring::Entry, String> {
    if provider != GEMINI && provider != HOME && !mind::needs_key(provider) {
        return Err("Nhà cung cấp này không dùng API key".into());
    }
    keyring::Entry::new("vn.oi.assistant", &format!("{provider}-api-key")).map_err(|e| e.to_string())
}

pub fn api_key(provider: &str) -> Result<Option<String>, String> {
    match entry(provider)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Không đọc được API key từ Keychain: {e}")),
    }
}

pub fn set_api_key(provider: &str, key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return match entry(provider)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        };
    }
    // Key được ghép vào địa chỉ kết nối hoặc tiêu đề HTTP, nên chỉ nhận ký tự an toàn.
    if !key.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err("API key có ký tự lạ. Hãy sao chép lại từ nơi tạo key.".into());
    }
    entry(provider)?.set_password(key).map_err(|e| format!("Không lưu được vào Keychain: {e}"))
}
