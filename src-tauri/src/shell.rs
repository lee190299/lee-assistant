//! Cửa sổ Lee nhường chỗ khi trợ lý thao tác trên ứng dụng khác.
use oi_core::screen::Shell;
use std::sync::Mutex;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

const FULL_MIN: LogicalSize<f64> = LogicalSize::new(340.0, 480.0);
const SMALL: LogicalSize<f64> = LogicalSize::new(260.0, 96.0);

pub struct Window {
    app: AppHandle,
    before: Mutex<Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>>,
}

impl Window {
    pub fn new(app: AppHandle) -> Self {
        Self { app, before: Mutex::default() }
    }

    fn window(&self) -> Option<WebviewWindow> {
        self.app.get_webview_window("main")
    }

    fn shrink(&self, w: &WebviewWindow) -> tauri::Result<()> {
        let mut before = self.before.lock().unwrap();
        if before.is_none() {
            *before = Some((w.outer_position()?, w.inner_size()?));
        }
        w.set_min_size(None::<LogicalSize<f64>>)?;
        w.set_size(SMALL)?;
        if let Some(m) = w.current_monitor()? {
            let margin = (12.0 * m.scale_factor()) as i32;
            let width = (SMALL.width * m.scale_factor()) as i32;
            // Góc trên phải, dưới thanh menu.
            w.set_position(PhysicalPosition::new(m.position().x + m.size().width as i32 - width - margin, m.position().y + margin * 3))?;
        }
        Ok(())
    }

    fn restore(&self, w: &WebviewWindow) -> tauri::Result<()> {
        if let Some((position, size)) = self.before.lock().unwrap().take() {
            w.set_size(size)?;
            w.set_position(position)?;
            w.set_min_size(Some(FULL_MIN))?;
        }
        Ok(())
    }
}

impl Shell for Window {
    fn passthrough(&self, on: bool) {
        if let Some(w) = self.window() {
            let _ = w.set_ignore_cursor_events(on);
        }
    }
    fn compact(&self, on: bool) {
        if let Some(w) = self.window() {
            let _ = if on { self.shrink(&w) } else { self.restore(&w) };
        }
    }
}
