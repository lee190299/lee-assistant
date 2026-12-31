//! API key nằm trong kho mật khẩu của hệ điều hành (Keychain); phần còn lại là JSON.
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
}

impl Default for Settings {
    fn default() -> Self {
        Self { model: MODELS[0].into(), vision_model: VISION_MODELS[0].into(), half_duplex: false, local_ears: true }
    }
}

fn known(s: &Settings) -> bool {
    MODELS.contains(&s.model.as_str()) && VISION_MODELS.contains(&s.vision_model.as_str())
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
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("settings.json"), json).map_err(|e| e.to_string())
}

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("vn.oi.assistant", "gemini-api-key").map_err(|e| e.to_string())
}

pub fn api_key() -> Result<Option<String>, String> {
    match entry()?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Không đọc được API key từ Keychain: {e}")),
    }
}

pub fn set_api_key(key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        };
    }
    // Key được ghép vào địa chỉ kết nối, nên chỉ nhận ký tự an toàn.
    if !key.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err("API key có ký tự lạ. Hãy sao chép lại từ Google AI Studio.".into());
    }
    entry()?.set_password(key).map_err(|e| format!("Không lưu được vào Keychain: {e}"))
}
