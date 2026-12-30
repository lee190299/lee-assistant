//! "Mắt và tay": đọc các nút trên cửa sổ rồi bấm, gõ, cuộn.
//! Phần chạm vào hệ điều hành là của BUADive (thư mục vendor/, giấy phép MIT).
use crate::platform::Res;
use async_trait::async_trait;
use buadive_cursor as cursor;
pub use buadive_uia::{Rect, TargetVerification, UiAction, UiNode, UiSnapshot, WindowInfo};
use buadive_uia::UiaEngine;
use std::{sync::OnceLock, time::Duration};
use tokio::time::sleep;

const MAX_NODES: usize = 140;

#[async_trait]
pub trait Screen: Send + Sync {
    /// Hệ điều hành đã cho phép đọc và điều khiển ứng dụng khác chưa.
    fn has_access(&self) -> bool;
    fn request_access(&self);
    /// Cửa sổ trên cùng không phải của Ơi.
    async fn front(&self) -> Res<WindowInfo>;
    async fn snapshot(&self, window: isize) -> Res<UiSnapshot>;
    async fn verify(&self, node: &UiNode) -> Res<TargetVerification>;
    async fn press(&self, window: isize, node: &UiNode) -> Res<()>;
    async fn focus(&self, window: isize, node: &UiNode) -> Res<()>;
    async fn focused(&self) -> Res<Option<UiNode>>;
    async fn insert_text(&self, window: isize, text: &str, replace: bool) -> Res<()>;
    async fn keys(&self, window: isize, combo: &str) -> Res<()>;
    async fn scroll(&self, window: isize, at: (i32, i32), direction: &str, ticks: i32) -> Res<()>;
    async fn switch_tab(&self, window: isize, name: &str) -> Res<Option<String>>;
}

pub fn is_own_window(w: &WindowInfo) -> bool {
    let process = w.process_name.to_lowercase();
    matches!(process.trim_end_matches(".exe"), "oi" | "ơi") || w.title == "Ơi"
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
}

impl Desktop {
    fn engine(&self) -> Res<&UiaEngine> {
        self.engine.get_or_init(|| UiaEngine::start().map_err(text)).as_ref().map_err(Clone::clone)
    }

    /// Phím gõ phải tới đúng cửa sổ, tuyệt đối không rơi vào hộp xác nhận của Ơi.
    async fn bring_forward(&self, window: isize) -> Res<()> {
        blocking(move || cursor::focus_window_by_hwnd(window).map_err(text)).await?;
        let front = self.engine()?.foreground_window_info().await.map_err(text)?;
        if front.hwnd != window || is_own_window(&front) {
            return Err("Không đưa được cửa sổ cần dùng lên trước".into());
        }
        Ok(())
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
        let mut others = windows.into_iter().filter(|w| !w.is_minimized && !is_own_window(w));
        let first = others.next().ok_or("Không có cửa sổ nào đang mở")?;
        Ok(if first.is_foreground { first } else { others.find(|w| w.is_foreground).unwrap_or(first) })
    }

    async fn snapshot(&self, window: isize) -> Res<UiSnapshot> {
        self.engine()?.snapshot_window(window, MAX_NODES).await.map_err(text)
    }

    async fn verify(&self, n: &UiNode) -> Res<TargetVerification> {
        self.engine()?.verify_target(&n.id, &n.role, &n.name, n.rect).await.map_err(text)
    }

    async fn press(&self, window: isize, n: &UiNode) -> Res<()> {
        // App web (Zalo, Slack, Discord...) báo "đã bấm" cho dòng và nhóm mà không làm gì,
        // nên chỉ tin lệnh bấm trực tiếp ở những nút thật.
        let real_button = matches!(n.role.as_str(), "btn" | "link" | "tab" | "menu" | "chk" | "rad" | "combo");
        if real_button {
            if let Ok(done) = self.engine()?.invoke(&n.id).await {
                if done.used_pattern && !done.message.contains("LegacyIAccessible") {
                    return Ok(());
                }
            }
        }
        if n.rect.is_empty() {
            return Err("Nút này không nằm trên màn hình".into());
        }
        let (x, y) = n.center();
        blocking(move || {
            cursor::mouse_click(window, x, y, false, false)
                .map_err(|_| "Không bấm được. Nút có thể đang bị cửa sổ khác che, kể cả cửa sổ Ơi".to_string())
        })
        .await
    }

    async fn focus(&self, window: isize, n: &UiNode) -> Res<()> {
        self.bring_forward(window).await?;
        let focused = self.engine()?.focus(&n.id).await.is_ok_and(|r| r.used_pattern);
        if !focused {
            let (x, y) = n.center();
            blocking(move || cursor::mouse_click(window, x, y, false, false).map_err(text)).await?;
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

    async fn scroll(&self, window: isize, (x, y): (i32, i32), direction: &str, ticks: i32) -> Res<()> {
        let direction = direction.to_string();
        blocking(move || cursor::mouse_scroll(window, (x, y), &direction, ticks).map_err(text)).await
    }

    async fn switch_tab(&self, window: isize, name: &str) -> Res<Option<String>> {
        let tab = self.engine()?.activate_browser_tab(window, vec![name.to_string()]).await.map_err(text)?;
        Ok(tab.map(|t| t.title))
    }
}
