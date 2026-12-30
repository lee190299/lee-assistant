//! Mỗi hệ điều hành cài đặt `Platform`; phần còn lại của app không đổi.
use crate::apps::App;
use async_trait::async_trait;
use std::sync::Arc;
use url::Url;

// Biên dịch trên mọi hệ điều hành để lỗi lộ ra sớm; chỉ được dùng trên macOS.
pub mod macos;
/// Windows, và Linux ở mức thử nghiệm.
#[cfg(not(target_os = "macos"))]
pub mod generic;

pub type Res<T> = Result<T, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    Apps,
    Url,
    Volume,
    /// Đọc và điều khiển cửa sổ của ứng dụng khác.
    Screen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    pub level: u8,
    pub muted: bool,
}

#[async_trait]
pub trait Platform: Send + Sync {
    fn name(&self) -> &'static str;
    /// AI chỉ được biết tới công cụ mà máy này thật sự làm được.
    fn supports(&self, capability: Capability) -> bool;
    async fn installed_apps(&self) -> Res<Vec<App>>;
    async fn running_apps(&self) -> Res<Vec<App>>;
    async fn open_app(&self, app: &App) -> Res<()>;
    /// `true` nếu ứng dụng đã thoát hẳn, `false` nếu nó còn mở (thường vì đang hỏi lưu).
    async fn quit_app(&self, app: &App) -> Res<bool>;
    async fn open_url(&self, url: &Url) -> Res<()>;
    async fn volume(&self) -> Res<Volume>;
    async fn set_volume(&self, level: u8) -> Res<()>;
    async fn set_muted(&self, muted: bool) -> Res<()>;
}

pub fn current() -> Arc<dyn Platform> {
    #[cfg(target_os = "macos")]
    return Arc::new(macos::MacOs);
    #[cfg(not(target_os = "macos"))]
    Arc::new(generic::Generic::default())
}
