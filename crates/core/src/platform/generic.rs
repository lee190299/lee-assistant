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
        cfg!(windows) || capability != Capability::Volume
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
        blocking(|| speaker::with(|s| s.get())).await
    }
    async fn set_volume(&self, level: u8) -> Res<()> {
        blocking(move || speaker::with(|s| s.set(level))).await
    }
    async fn set_muted(&self, muted: bool) -> Res<()> {
        blocking(move || speaker::with(|s| s.mute(muted))).await
    }
}

/// Loa mặc định của Windows.
#[cfg(windows)]
mod speaker {
    use super::{Res, Volume};
    use windows::Win32::{
        Media::Audio::{eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator},
        System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED},
    };

    pub struct Speaker(IAudioEndpointVolume);

    fn told(e: windows::core::Error) -> String {
        format!("Không chỉnh được loa: {}", e.message())
    }

    pub fn with<T>(work: impl FnOnce(&Speaker) -> Res<T>) -> Res<T> {
        struct Com(bool);
        impl Drop for Com {
            fn drop(&mut self) {
                if self.0 { unsafe { CoUninitialize() } }
            }
        }
        // Luồng đã khởi tạo COM kiểu khác thì vẫn dùng được, chỉ không được đóng hộ nó.
        let _com = Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
        let speaker = unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(told)?;
            let device = all.GetDefaultAudioEndpoint(eRender, eConsole).map_err(|_| "Máy không có loa nào đang dùng được".to_string())?;
            Speaker(device.Activate(CLSCTX_ALL, None).map_err(told)?)
        };
        work(&speaker)
        // `speaker` được thả trước `_com`.
    }

    impl Speaker {
        pub fn get(&self) -> Res<Volume> {
            unsafe {
                let level = self.0.GetMasterVolumeLevelScalar().map_err(told)?;
                let muted = self.0.GetMute().map_err(told)?.as_bool();
                Ok(Volume { level: (level * 100.0).round() as u8, muted })
            }
        }
        pub fn set(&self, level: u8) -> Res<()> {
            unsafe { self.0.SetMasterVolumeLevelScalar(f32::from(level.min(100)) / 100.0, std::ptr::null()).map_err(told) }
        }
        pub fn mute(&self, muted: bool) -> Res<()> {
            unsafe { self.0.SetMute(muted, std::ptr::null()).map_err(told) }
        }
    }
}

#[cfg(not(windows))]
mod speaker {
    use super::{Res, Volume};
    pub struct Speaker;
    pub fn with<T>(_: impl FnOnce(&Speaker) -> Res<T>) -> Res<T> {
        Err("Chưa chỉnh được âm lượng trên máy này".into())
    }
    impl Speaker {
        pub fn get(&self) -> Res<Volume> { unreachable!() }
        pub fn set(&self, _: u8) -> Res<()> { unreachable!() }
        pub fn mute(&self, _: bool) -> Res<()> { unreachable!() }
    }
}
