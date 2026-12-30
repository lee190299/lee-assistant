//! Dựa trên danh mục ứng dụng và quản lý cửa sổ của BUADive.
use super::{Capability, Platform, Res, Volume};
use crate::{apps::App, screen::is_own_window};
use async_trait::async_trait;
use buadive_cursor::{manage_window_hwnd, AppCatalog, WindowAction};
use buadive_uia::{engine::enumerate_visible_windows, WindowInfo};
use std::{collections::HashSet, sync::{Arc, OnceLock}, time::Duration};
use url::Url;

#[derive(Default)]
pub struct Generic {
    catalog: Arc<OnceLock<AppCatalog>>,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn windows() -> Vec<WindowInfo> {
    enumerate_visible_windows().into_iter().filter(|w| !is_own_window(w)).collect()
}

fn process(w: &WindowInfo) -> &str {
    w.process_name.trim_end_matches(".exe").trim_end_matches(".EXE")
}

#[async_trait]
impl Platform for Generic {
    fn name(&self) -> &'static str {
        if cfg!(windows) { "Windows" } else { "Linux" }
    }
    fn supports(&self, capability: Capability) -> bool {
        capability != Capability::Volume
    }

    async fn installed_apps(&self) -> Res<Vec<App>> {
        let catalog = self.catalog.clone();
        blocking(move || {
            let apps = catalog.get_or_init(AppCatalog::new_indexed).search(None, usize::MAX);
            Ok(apps.into_iter().map(|a| App { name: a.name, path: a.launch_target.into() }).collect())
        })
        .await
    }

    async fn running_apps(&self) -> Res<Vec<App>> {
        blocking(|| {
            let mut seen = HashSet::new();
            Ok(windows().iter().filter(|w| seen.insert(w.process_name.clone()))
                .map(|w| App { name: process(w).to_string(), path: w.process_name.clone().into() }).collect())
        })
        .await
    }

    async fn open_app(&self, app: &App) -> Res<()> {
        let (catalog, name) = (self.catalog.clone(), app.name.clone());
        blocking(move || {
            catalog.get_or_init(AppCatalog::new_indexed).launch_app(&name, None).map(drop).map_err(|e| e.to_string())
        })
        .await
    }

    async fn quit_app(&self, app: &App) -> Res<bool> {
        let name = app.path.to_string_lossy().to_string();
        blocking(move || {
            let open = || windows().into_iter().filter(|w| w.process_name == name).collect::<Vec<_>>();
            for w in open() {
                manage_window_hwnd(w.hwnd, WindowAction::Close).map_err(|e| e.to_string())?;
            }
            for _ in 0..5 {
                std::thread::sleep(Duration::from_millis(400));
                if open().is_empty() {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await
    }

    async fn open_url(&self, url: &Url) -> Res<()> {
        let url = url.to_string();
        blocking(move || AppCatalog::open_url(&url).map(drop).map_err(|e| e.to_string())).await
    }

    async fn volume(&self) -> Res<Volume> {
        Err("Chưa chỉnh được âm lượng trên máy này".into())
    }
    async fn set_volume(&self, _: u8) -> Res<()> {
        Err("Chưa chỉnh được âm lượng trên máy này".into())
    }
    async fn set_muted(&self, _: bool) -> Res<()> {
        Err("Chưa chỉnh được âm lượng trên máy này".into())
    }
}
