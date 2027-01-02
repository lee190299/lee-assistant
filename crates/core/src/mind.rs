//! Các model khác ngoài Gemini Live, nối qua lớp kết nối của BUADive: gói Codex, Claude Code,
//! Antigravity đã đăng nhập sẵn trên máy, hoặc API kiểu OpenAI (cả model chạy trên máy) và Anthropic.
use crate::sight::{Brain, BrainError, Move};
use async_trait::async_trait;
use buadive_core::{ByokConfig, ProviderKind, ReasoningEffort};
use buadive_providers::{discovery, types::{ChatImage, ProviderStatus, TurnDelta, TurnRequest}, ProviderEngine};
use serde::{de::DeserializeOwned, Serialize};
use std::{sync::{atomic::{AtomicU32, Ordering}, Arc, OnceLock}, time::Duration};

/// Một model nhận chữ (và ảnh), trả chữ, tự nhớ các lượt trước cho tới khi `fresh`.
#[async_trait]
pub trait Mind: Send + Sync {
    async fn turn(&self, system: &str, prompt: &str, jpeg: Option<&str>, fresh: bool) -> Result<String, String>;
    /// Như `turn`, nhưng báo ngay từng mẩu chữ khi model đang viết.
    async fn turn_live(&self, system: &str, prompt: &str, fresh: bool, _on_text: &(dyn Fn(&str) + Send + Sync)) -> Result<String, String> {
        self.turn(system, prompt, None, fresh).await
    }
    /// Khởi động trước để câu đầu tiên không phải chờ.
    async fn warm(&self, _system: &str) {}
    /// Bỏ lượt đang chờ.
    async fn cancel(&self) {}
}

struct Offer {
    kind: ProviderKind,
    label: &'static str,
    /// Nhanh và đủ dùng để điều khiển máy.
    model: &'static str,
    hint: &'static str,
}

/// Không có OpenCode, Cursor, Kiro: các CLI này có thể tự chạy lệnh trên máy mà không qua luật hỏi trước của Lee.
const OFFERS: &[Offer] = &[
    Offer { kind: ProviderKind::Codex, label: "ChatGPT (qua Codex)", model: "gpt-6.1-terra", hint: "npm install -g @openai/codex" },
    Offer { kind: ProviderKind::Claude, label: "Claude (qua Claude Code)", model: "claude-haiku-5-5", hint: "npm install -g @anthropic-ai/claude-code" },
    Offer { kind: ProviderKind::Antigravity, label: "Gemini (qua Antigravity)", model: "gemini-helium", hint: "curl -fsSL https://antigravity.google/cli/install.sh | bash" },
    Offer { kind: ProviderKind::OpenAiByok, label: "API kiểu OpenAI, cả model trên máy", model: "gpt-5.4-mini", hint: "" },
    Offer { kind: ProviderKind::AnthropicByok, label: "API Anthropic", model: "claude-haiku-5-5", hint: "" },
];

fn offer(id: &str) -> Option<&'static Offer> {
    OFFERS.iter().find(|o| o.kind.id() == id)
}

/// `id` là nhà cung cấp dùng được qua lớp này (Gemini Live đi đường riêng).
pub fn known(id: &str) -> bool {
    offer(id).is_some()
}

pub fn needs_key(id: &str) -> bool {
    offer(id).is_some_and(|o| o.kind.is_byok())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    pub model: &'static str,
    pub models: Vec<String>,
    /// Dùng API key thay vì gói đăng nhập sẵn.
    pub needs_key: bool,
    pub installed: bool,
    /// `None` là không rõ.
    pub signed_in: Option<bool>,
    /// Vì sao chưa dùng được; rỗng là dùng được.
    pub why: String,
    /// Lệnh người dùng cần chạy trong Terminal, nếu có.
    pub todo: String,
}

/// Còn thiếu gì thì CLI mới dùng được, và lệnh để sửa.
fn missing(s: &ProviderStatus, install: &str) -> (String, String) {
    if s.kind.is_byok() {
        Default::default()
    } else if !s.installed {
        ("Máy chưa cài".into(), install.into())
    } else if let Some(old) = s.needs_update() {
        (format!("Bản {} đã cũ, cần từ {} trở lên", old.installed, old.required), old.update_command.clone())
    } else if s.signed_in == Some(false) {
        ("Chưa đăng nhập".into(), s.login_command.clone())
    } else {
        Default::default()
    }
}

/// `live` hỏi thẳng từng CLI xem có model nào, mất vài giây.
pub async fn providers(live: bool) -> Vec<Provider> {
    let ask = OFFERS.iter().map(|o| async move {
        let s = discovery::discover_provider(o.kind.clone(), live, None).await;
        let (why, todo) = missing(&s, o.hint);
        Provider {
            id: o.kind.id(), label: o.label, model: o.model, needs_key: o.kind.is_byok(),
            models: s.models.into_iter().map(|m| m.id).collect(),
            installed: s.installed, signed_in: s.signed_in, why, todo,
        }
    });
    futures_util::future::join_all(ask).await
}

pub(crate) fn on_this_machine(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".local"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Key đi kèm mọi yêu cầu, nên chỉ cho http với máy trong nhà.
pub fn check_base_url(raw: &str) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Ok(());
    }
    match url::Url::parse(raw.trim()) {
        Ok(u) if u.scheme() == "https" || (u.scheme() == "http" && on_this_machine(&u)) => Ok(()),
        Ok(u) if u.scheme() == "http" => Err("Địa chỉ API phải bắt đầu bằng https:// (http:// chỉ dùng cho máy trong nhà)".into()),
        _ => Err("Địa chỉ API không đúng dạng, ví dụ: http://localhost:11434/v1".into()),
    }
}

pub struct EngineMind {
    engine: ProviderEngine,
    kind: ProviderKind,
    byok: ByokConfig,
    model: String,
    /// Lý do chắc chắn không dùng được, như chưa đăng nhập; báo ngay thay vì để CLI im lặng gần một phút.
    blocked: OnceLock<String>,
}

impl EngineMind {
    pub fn new(provider: &str, model: &str, base_url: &str, key: &str) -> Result<Self, String> {
        let offer = offer(provider).ok_or("Nhà cung cấp model không được hỗ trợ")?;
        check_base_url(base_url)?;
        let model = if model.trim().is_empty() { offer.model } else { model.trim() };
        // Ollama, LM Studio không cần key nhưng lớp kết nối đòi phải có chữ gì đó.
        let local = url::Url::parse(base_url.trim()).is_ok_and(|u| on_this_machine(&u));
        let key = if key.trim().is_empty() && local { "local" } else { key.trim() };
        if offer.kind.is_byok() && key.is_empty() {
            return Err(format!("Chưa có API key cho {}. Hãy nhập trong Cài đặt.", offer.label));
        }
        let mut byok = ByokConfig::default();
        match offer.kind {
            ProviderKind::OpenAiByok => (byok.openai_api_key, byok.openai_base_url) = (key.into(), base_url.trim().into()),
            ProviderKind::AnthropicByok => byok.anthropic_api_key = key.into(),
            _ => {}
        }
        // Cách ly: CLI không nạp hook, MCP hay skill riêng của người dùng.
        let engine = ProviderEngine::new().with_cli_isolation(true);
        Ok(Self { engine, kind: offer.kind.clone(), byok, model: model.into(), blocked: OnceLock::new() })
    }

    /// Hỏi CLI xem đã cài và đăng nhập chưa.
    async fn check(&self) {
        if self.kind.is_byok() {
            return;
        }
        let s = discovery::discover_provider(self.kind.clone(), false, None).await;
        let Some(offer) = OFFERS.iter().find(|o| o.kind == self.kind) else { return };
        let (why, todo) = missing(&s, offer.hint);
        if !why.is_empty() {
            let _ = self.blocked.set(format!("{}: {why}. Chạy trong Terminal: {todo}", offer.label));
        }
    }

    async fn ask(
        &self, system: &str, prompt: &str, jpeg: Option<&str>, fresh: bool, live: Option<tokio::sync::mpsc::UnboundedSender<TurnDelta>>,
    ) -> Result<String, String> {
        if let Some(why) = self.blocked.get() {
            return Err(why.clone());
        }
        let request = TurnRequest {
            system_prompt: system.into(),
            prompt: prompt.into(),
            images: jpeg.map(|d| ChatImage { mime_type: "image/jpeg".into(), base64_data: d.into() }).into_iter().collect(),
            model: self.model.clone(),
            effort: ReasoningEffort::Low,
            codex_fast: false,
            new_session: fresh,
        };
        let reply = tokio::time::timeout(Duration::from_secs(90), self.engine.send_turn(&self.kind, &self.byok, &request, live)).await;
        match reply {
            Ok(Ok(r)) => Ok(r.raw_text),
            Ok(Err(e)) => Err(explain(&self.kind, &format!("{e:#}"))),
            Err(_) => Err(explain(&self.kind, "timed out")),
        }
    }

    /// Tắt các CLI đang chạy nền.
    pub async fn close(&self) {
        self.engine.shutdown_all().await;
    }
}

/// Lỗi của CLI và API viết bằng tiếng Anh, dài và khó hiểu.
fn explain(kind: &ProviderKind, error: &str) -> String {
    let (label, hint) = OFFERS.iter().find(|o| o.kind == *kind).map_or(("Model", ""), |o| (o.label, o.hint));
    let low = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(&["not found in path"]) {
        format!("Máy chưa cài {label}. {}", if hint.is_empty() { String::new() } else { format!("Chạy trong Terminal: {hint}") })
    } else if has(&["401", "403", "unauthorized", "not logged in", "sign in", "sign-in", "log in", "login", "authentication", "invalid api key", "invalid_api_key", "invalid x-api-key"]) {
        if kind.is_byok() { format!("{label} từ chối API key. Hãy kiểm tra lại trong Cài đặt.") }
        else { format!("{label} chưa đăng nhập. Chạy trong Terminal: {}", discovery::login_command_for_provider(kind)) }
    } else if has(&["429", "quota", "rate limit", "rate_limit", "usage limit", "credit", "billing"]) {
        format!("{label} đã hết lượt dùng, hãy chờ hoặc đổi model.")
    } else if has(&["timed out", "timeout", "seconds to respond"]) {
        format!("{label} trả lời quá lâu.")
    } else if has(&["error sending request", "connection refused", "dns"]) {
        format!("Không kết nối được tới {label}. Hãy kiểm tra mạng hoặc địa chỉ API.")
    } else {
        format!("{label} báo lỗi: {}", error.chars().take(160).collect::<String>())
    }
}

#[async_trait]
impl Mind for EngineMind {
    async fn turn(&self, system: &str, prompt: &str, jpeg: Option<&str>, fresh: bool) -> Result<String, String> {
        self.ask(system, prompt, jpeg, fresh, None).await
    }

    async fn turn_live(&self, system: &str, prompt: &str, fresh: bool, on_text: &(dyn Fn(&str) + Send + Sync)) -> Result<String, String> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let reading = async {
            while let Some(delta) = rx.recv().await {
                if let TurnDelta::Text(text) = delta { on_text(&text); }
            }
        };
        tokio::join!(self.ask(system, prompt, None, fresh, Some(tx)), reading).0
    }

    async fn warm(&self, system: &str) {
        self.check().await;
        if !self.kind.is_byok() && self.blocked.get().is_none() {
            let _ = self.engine.warm_up_session(self.kind.clone(), &self.model, ReasoningEffort::Low, system).await;
        }
    }

    async fn cancel(&self) {
        self.engine.cancel_inflight(&self.kind).await;
    }
}

/// Lấy đối tượng JSON đầu tiên, bỏ qua lời dẫn và khung ```.
pub fn first_json<T: DeserializeOwned>(text: &str) -> Option<T> {
    text.match_indices('{').take(5)
        .find_map(|(at, _)| serde_json::Deserializer::from_str(&text[at..]).into_iter::<T>().next()?.ok())
}

/// Dùng cùng model để nhìn ảnh khi chơi game.
pub struct MindBrain {
    mind: Arc<dyn Mind>,
    turns: AtomicU32,
}

impl MindBrain {
    pub fn new(mind: Arc<dyn Mind>) -> Self {
        Self { mind, turns: AtomicU32::new(0) }
    }
}

const SHAPE: &str = r#"Chỉ trả về đúng một đối tượng JSON, không thêm lời nào:
{"thought":"tiếng Việt, tối đa 15 từ","status":"continue|finished|stuck","steps":[{"action":"key|click|double_click|drag|wait","key":"up","ms":100,"x":0,"y":0,"x2":0,"y2":0,"label":"tên thứ được bấm"}]}
x, y, x2, y2 từ 0 đến 1000 tính trên ảnh, gốc ở góc trên bên trái. Bỏ các trường không dùng."#;

#[async_trait]
impl Brain for MindBrain {
    async fn next(&self, task: &str, jpeg: &str) -> Result<Move, BrainError> {
        // Làm mới định kỳ để ảnh cũ không chất đống.
        let fresh = self.turns.fetch_add(1, Ordering::Relaxed) % 8 == 0;
        let reply = self.mind.turn(SHAPE, task, Some(jpeg), fresh).await
            .map_err(|e| BrainError::Wait(Duration::from_secs(3), e))?;
        first_json(&reply).ok_or_else(|| BrainError::Wait(Duration::from_secs(1), "Model trả lời không đúng dạng".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_the_key_and_explains_errors() {
        for ok in ["", "https://openrouter.ai/api/v1", "http://localhost:11434/v1", "http://192.168.1.9:1234/v1"] {
            assert!(check_base_url(ok).is_ok(), "{ok}");
        }
        for bad in ["http://example.com/v1", "http://localhost.evil.com/v1", "ftp://localhost", "localhost:11434"] {
            assert!(check_base_url(bad).is_err(), "{bad}");
        }
        assert!(EngineMind::new("openai-byok", "", "", "").is_err());
        assert!(EngineMind::new("openai-byok", "qwen", "http://localhost:11434/v1", "").is_ok());
        assert!(EngineMind::new("opencode", "", "", "").is_err());
        assert!(explain(&ProviderKind::Codex, "CLI 'codex' not found in PATH").contains("npm install"));
        assert!(explain(&ProviderKind::Claude, "Claude error: Not logged in").contains("claude auth login"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_old_cli_comes_with_its_update_command() {
        use buadive_providers::cli_version::{check_version, CliVersion};
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("lee-agy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let agy = dir.join("agy");
        std::fs::write(&agy, "#!/bin/sh\necho 1.0.15\n").unwrap();
        std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
        let CliVersion::Outdated(old) = check_version(&ProviderKind::Antigravity, &agy).await else { panic!() };
        let mut s = discovery::discover_provider(ProviderKind::Antigravity, false, None).await;
        (s.installed, s.outdated) = (true, Some(old));
        let (why, todo) = missing(&s, "cài");
        assert!(why.contains("1.0.15") && why.contains("1.5.28"), "{why}");
        assert!(todo.ends_with("agy update"), "{todo}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn finds_json_in_chatter() {
        let v: serde_json::Value = first_json("Đây nhé:\n```json\n{\"say\":\"ok\"}\n```").unwrap();
        assert_eq!(v["say"], "ok");
        assert!(first_json::<serde_json::Value>("không có gì").is_none());
    }
}
