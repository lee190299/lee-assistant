//! "Mắt và tay": đọc các nút trên cửa sổ rồi bấm, gõ, cuộn.
//! Phần chạm vào hệ điều hành là của BUADive (thư mục vendor/, giấy phép MIT).
use crate::{platform::Res, scroll};
use async_trait::async_trait;
use buadive_cursor as cursor;
pub use buadive_uia::{Rect, TargetVerification, UiAction, UiNode, UiSnapshot, WindowInfo};
use buadive_uia::UiaEngine;
use std::{sync::{atomic::{AtomicIsize, Ordering}, Arc, OnceLock}, time::Duration};
use tokio::time::sleep;

const MAX_NODES: usize = 140;

#[async_trait]
pub trait Screen: Send + Sync {
    /// Hệ điều hành đã cho phép đọc và điều khiển ứng dụng khác chưa.
    fn has_access(&self) -> bool;
    fn request_access(&self);
    /// Cửa sổ trên cùng không phải của Lee.
    async fn front(&self) -> Res<WindowInfo>;
    async fn snapshot(&self, window: isize) -> Res<UiSnapshot>;
    async fn verify(&self, node: &UiNode) -> Res<TargetVerification>;
    async fn press(&self, window: isize, node: &UiNode, double: bool) -> Res<()>;
    async fn focus(&self, window: isize, node: &UiNode) -> Res<()>;
    async fn focused(&self) -> Res<Option<UiNode>>;
    async fn insert_text(&self, window: isize, text: &str, replace: bool) -> Res<()>;
    async fn keys(&self, window: isize, combo: &str) -> Res<()>;
    /// Cuộn êm một quãng `pixels` trong `duration`. `steady` là tốc độ đều, để đọc.
    async fn scroll(&self, window: isize, at: (i32, i32), direction: &str, pixels: i32, duration: Duration, steady: bool) -> Res<()>;
    async fn switch_tab(&self, window: isize, name: &str) -> Res<Option<String>>;

    /// Hệ điều hành đã cho phép chụp màn hình chưa.
    fn has_sight(&self) -> bool;
    fn request_sight(&self);
    /// Ảnh JPEG (base64) của một vùng màn hình.
    async fn capture(&self, area: Rect) -> Res<String>;
    async fn hold(&self, window: isize, key: &str, time: Duration) -> Res<()>;
    async fn click_at(&self, window: isize, at: (i32, i32), double: bool) -> Res<()>;
    async fn drag(&self, window: isize, from: (i32, i32), to: (i32, i32)) -> Res<()>;
    /// Thu nhỏ cửa sổ Lee vào góc khi cần nhìn rõ cả màn hình.
    fn compact(&self, _on: bool) {}
}

/// Việc mà lõi cần cửa sổ Lee làm giúp.
pub trait Shell: Send + Sync {
    /// Cho cú bấm và cuộn xuyên qua cửa sổ Lee, vốn luôn nằm trên cùng.
    fn passthrough(&self, on: bool);
    fn compact(&self, on: bool);
}

struct Passthrough(Option<Arc<dyn Shell>>);

impl Passthrough {
    async fn on(shell: &Option<Arc<dyn Shell>>) -> Self {
        if let Some(s) = shell {
            s.passthrough(true);
            sleep(Duration::from_millis(30)).await;
        }
        Self(shell.clone())
    }
}

impl Drop for Passthrough {
    fn drop(&mut self) {
        if let Some(s) = self.0.take() {
            // Cú bấm vừa gửi còn trên đường tới cửa sổ bên dưới.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(60));
                s.passthrough(false);
            });
        }
    }
}

pub fn is_own_window(w: &WindowInfo) -> bool {
    // Không xét tiêu đề: cửa sổ chat với một người tên Lee không phải là app này.
    let process = w.process_name.to_lowercase();
    matches!(process.trim_end_matches(".exe"), "lee" | "oi")
}

pub fn copy_text(new: &str) -> Res<()> {
    cursor::clipboard_write_text(new).map_err(text)
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Lệnh chuột phím có nhịp chờ bên trong, nên chạy ở luồng riêng.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Res<T> {
    tokio::task::spawn_blocking(f).await.map_err(text)?
}

#[derive(Default)]
pub struct Desktop {
    engine: OnceLock<Result<UiaEngine, String>>,
    shell: Option<Arc<dyn Shell>>,
    /// Cửa sổ dùng gần nhất không phải của Lee.
    last_front: Arc<AtomicIsize>,
}

impl Desktop {
    fn engine(&self) -> Res<&UiaEngine> {
        self.engine.get_or_init(|| UiaEngine::start().map_err(text)).as_ref().map_err(Clone::clone)
    }

    pub fn new(shell: Arc<dyn Shell>) -> Self {
        let desktop = Self { shell: Some(shell), ..Default::default() };
        // Khi người dùng bấm vào Lee, hệ điều hành không còn cho biết trước đó họ đang ở đâu.
        #[cfg(not(target_os = "linux"))]
        {
            let last = Arc::downgrade(&desktop.last_front);
            std::thread::spawn(move || {
                while let Some(last) = last.upgrade() {
                    note_front(&last);
                    drop(last);
                    std::thread::sleep(Duration::from_millis(800));
                }
            });
        }
        desktop
    }

    /// Gọi ngay trước khi cửa sổ Lee hiện lên.
    pub fn remember_front(&self) {
        #[cfg(not(target_os = "linux"))]
        note_front(&self.last_front);
    }

    /// Phím gõ phải tới đúng ứng dụng, tuyệt đối không rơi vào hộp xác nhận của Lee.
    /// So theo ứng dụng vì chính nó có thể vừa mở thêm hộp thoại lên trước.
    async fn bring_forward(&self, window: isize) -> Res<()> {
        let engine = self.engine()?;
        let owner = engine.list_windows().await.map_err(text)?.into_iter().find(|w| w.hwnd == window)
            .ok_or("Cửa sổ cần dùng đã đóng")?.process_name;
        let _ = blocking(move || cursor::focus_window_by_hwnd(window).map_err(text)).await;
        for _ in 0..12 {
            let front = engine.foreground_window_info().await.map_err(text)?;
            if front.process_name == owner && !is_own_window(&front) {
                return Ok(());
            }
            sleep(Duration::from_millis(80)).await;
        }
        Err(format!("Không đưa được {owner} lên trước. Hãy nhờ người dùng bấm vào cửa sổ đó một lần"))
    }
}

#[cfg(not(target_os = "linux"))]
fn note_front(last: &AtomicIsize) {
    #[cfg(target_os = "macos")]
    let front = buadive_uia::foreground_window();
    #[cfg(not(target_os = "macos"))]
    let front = buadive_uia::engine::enumerate_visible_windows().into_iter().find(|w| w.is_foreground);
    #[cfg(target_os = "macos")]
    let own = front.as_ref().and_then(|w| buadive_uia::window_pid(w.hwnd)) == Some(std::process::id() as i32);
    #[cfg(not(target_os = "macos"))]
    let own = false;
    if let Some(w) = front.filter(|w| !own && !is_own_window(w)) {
        last.store(w.hwnd, Ordering::Relaxed);
    }
}

#[async_trait]
impl Screen for Desktop {
    #[cfg(target_os = "macos")]
    fn has_access(&self) -> bool {
        buadive_uia::ax::trusted()
    }
    #[cfg(target_os = "macos")]
    fn request_access(&self) {
        buadive_uia::ax::request_access();
    }
    #[cfg(not(target_os = "macos"))]
    fn has_access(&self) -> bool {
        true
    }
    #[cfg(not(target_os = "macos"))]
    fn request_access(&self) {}

    async fn front(&self) -> Res<WindowInfo> {
        let windows = self.engine()?.list_windows().await.map_err(text)?;
        let others: Vec<_> = windows.into_iter().filter(|w| !w.is_minimized && !is_own_window(w)).collect();
        let last = self.last_front.load(Ordering::Relaxed);
        // Cửa sổ đầu danh sách có thể là lớp phủ của app khác, nên chỉ dùng khi không còn cách nào.
        let pick = others.iter().find(|w| w.is_foreground)
            .or_else(|| others.iter().find(|w| w.hwnd == last))
            .or_else(|| others.first())
            .ok_or("Không có cửa sổ nào đang mở")?;
        self.last_front.store(pick.hwnd, Ordering::Relaxed);
        Ok(pick.clone())
    }

    async fn snapshot(&self, window: isize) -> Res<UiSnapshot> {
        self.engine()?.snapshot_window(window, MAX_NODES).await.map_err(text)
    }

    async fn verify(&self, n: &UiNode) -> Res<TargetVerification> {
        self.engine()?.verify_target(&n.id, &n.role, &n.name, n.rect).await.map_err(text)
    }

    async fn press(&self, window: isize, n: &UiNode, double: bool) -> Res<()> {
        // App web (Zalo, Slack, Discord...) báo "đã bấm" cho dòng và nhóm mà không làm gì,
        // nên chỉ tin lệnh bấm trực tiếp ở những nút thật.
        let real_button = matches!(n.role.as_str(), "btn" | "link" | "tab" | "menu" | "chk" | "rad" | "combo");
        if real_button && !double {
            if let Ok(done) = self.engine()?.invoke(&n.id).await {
                if done.used_pattern && !done.message.contains("LegacyIAccessible") {
                    return Ok(());
                }
            }
        }
        if n.rect.is_empty() {
            return Err("Nút này không nằm trên màn hình".into());
        }
        self.click_at(window, n.center(), double).await
    }

    async fn focus(&self, window: isize, n: &UiNode) -> Res<()> {
        self.bring_forward(window).await?;
        let focused = self.engine()?.focus(&n.id).await.is_ok_and(|r| r.used_pattern);
        if !focused {
            self.click_at(window, n.center(), false).await?;
        }
        sleep(Duration::from_millis(80)).await;
        Ok(())
    }

    async fn focused(&self) -> Res<Option<UiNode>> {
        self.engine()?.query_focused().await.map_err(text)
    }

    async fn insert_text(&self, window: isize, new: &str, replace: bool) -> Res<()> {
        self.bring_forward(window).await?;
        let new = new.to_string();
        blocking(move || {
            use cursor::ClipboardContent;
            let (all, paste) = if cfg!(target_os = "macos") { ("cmd+a", "cmd+v") } else { ("ctrl+a", "ctrl+v") };
            if replace {
                cursor::send_hotkey(all).map_err(text)?;
                std::thread::sleep(Duration::from_millis(40));
            }
            // Dán thay vì gõ từng phím: bộ gõ Telex/VNI sẽ biến chữ có dấu thành sai.
            const LIMIT: usize = 32_000;
            let old = cursor::clipboard_read(LIMIT).map_err(text)?;
            let restore = match old {
                ClipboardContent::Text(t) if t.chars().count() < LIMIT => Some(t),
                ClipboardContent::Empty => None,
                // Không đánh mất ảnh hay văn bản rất dài trong bộ nhớ tạm của người dùng.
                _ if new.contains('\n') => return Err("Bộ nhớ tạm đang giữ ảnh. Hãy sao chép thứ khác rồi thử lại".into()),
                _ => return cursor::type_unicode_text(&new).map_err(text),
            };
            cursor::clipboard_write_text(&new).map_err(text)?;
            let pasted = cursor::send_hotkey(paste).map_err(text);
            std::thread::sleep(Duration::from_millis(350));
            // Người dùng có thể vừa sao chép thứ khác; chỉ trả lại nếu vẫn là chữ của ta.
            if let Ok(ClipboardContent::Text(now)) = cursor::clipboard_read(LIMIT) {
                if now == new {
                    let _ = cursor::clipboard_write_text(restore.as_deref().unwrap_or(""));
                }
            }
            pasted
        })
        .await
    }

    async fn keys(&self, window: isize, combo: &str) -> Res<()> {
        self.bring_forward(window).await?;
        let combo = combo.to_string();
        blocking(move || cursor::send_hotkey(&combo).map_err(text)).await
    }

    async fn scroll(&self, window: isize, at: (i32, i32), direction: &str, pixels: i32, duration: Duration, steady: bool) -> Res<()> {
        let _through = Passthrough::on(&self.shell).await;
        scroll::run(window, at, direction, pixels, duration, steady).await
    }

    async fn switch_tab(&self, window: isize, name: &str) -> Res<Option<String>> {
        let tab = self.engine()?.activate_browser_tab(window, vec![name.to_string()]).await.map_err(text)?;
        Ok(tab.map(|t| t.title))
    }

    #[cfg(target_os = "macos")]
    fn has_sight(&self) -> bool {
        cursor::screenshot::can_record_screen()
    }
    #[cfg(target_os = "macos")]
    fn request_sight(&self) {
        cursor::screenshot::request_screen_recording();
    }
    #[cfg(not(target_os = "macos"))]
    fn has_sight(&self) -> bool {
        true
    }
    #[cfg(not(target_os = "macos"))]
    fn request_sight(&self) {}

    async fn capture(&self, r: Rect) -> Res<String> {
        blocking(move || {
            let scope = cursor::ScreenshotScope::Region { left: r.left, top: r.top, width: r.width(), height: r.height() };
            cursor::capture_screenshot(cursor::ScreenResolution::P720, scope, &[]).map(|s| s.base64_data).map_err(text)
        })
        .await
    }

    async fn hold(&self, window: isize, key: &str, time: Duration) -> Res<()> {
        self.bring_forward(window).await?;
        let key = key.to_string();
        blocking(move || cursor::hold_key(window, &key, time.as_millis() as u64, || false).map(drop).map_err(text)).await
    }

    async fn click_at(&self, window: isize, (x, y): (i32, i32), double: bool) -> Res<()> {
        let _through = Passthrough::on(&self.shell).await;
        blocking(move || {
            cursor::mouse_click(window, x, y, false, double)
                .map_err(|e| format!("Không bấm được, chỗ đó có thể đang bị cửa sổ khác che ({e})"))
        })
        .await
    }

    async fn drag(&self, window: isize, from: (i32, i32), to: (i32, i32)) -> Res<()> {
        let _through = Passthrough::on(&self.shell).await;
        blocking(move || cursor::mouse_drag(window, from.0, from.1, to.0, to.1).map_err(text)).await
    }

    fn compact(&self, on: bool) {
        if let Some(s) = &self.shell {
            s.compact(on);
        }
    }
}
