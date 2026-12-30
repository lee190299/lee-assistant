use super::{Capability, Platform, Res, Volume};
use crate::apps::App;
use async_trait::async_trait;
use std::{ffi::OsStr, path::{Path, PathBuf}, time::Duration};
use tokio::process::Command;
use url::Url;

pub struct MacOs;

// Dữ liệu từ AI luôn đi qua argv, không bao giờ được ghép vào mã script.
const RUNNING_JS: &str = r#"
ObjC.import('AppKit');
function run() {
  const out = [];
  for (const a of $.NSWorkspace.sharedWorkspace.runningApplications.js) {
    if (a.activationPolicy != 0 || a.bundleURL.isNil()) continue;
    out.push({ name: a.localizedName.js, path: a.bundleURL.path.js });
  }
  return JSON.stringify(out);
}"#;
const QUIT_JS: &str = r#"
ObjC.import('AppKit');
function run(argv) {
  let n = 0;
  for (const a of $.NSWorkspace.sharedWorkspace.runningApplications.js) {
    if (a.bundleURL.isNil() || a.bundleURL.path.js !== argv[0]) continue;
    if (a.terminate) n++;
  }
  return String(n);
}"#;

async fn run<I, S>(program: &str, args: I) -> Res<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new(program).args(args).kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(10), output)
        .await
        .map_err(|_| "Máy không phản hồi sau 10 giây".to_string())?
        .map_err(|e| format!("Không chạy được {program}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn app_at(path: PathBuf) -> Option<App> {
    (path.extension()? == "app").then_some(())?;
    Some(App { name: path.file_stem()?.to_str()?.to_string(), path })
}

fn scan(dir: &Path, depth: u8, found: &mut Vec<App>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for path in entries.flatten().map(|e| e.path()) {
        if let Some(app) = app_at(path.clone()) {
            if !found.iter().any(|a| a.name == app.name) {
                found.push(app);
            }
        } else if depth > 0 && path.is_dir() {
            scan(&path, depth - 1, found);
        }
    }
}

fn parse_running(json: &str) -> Res<Vec<App>> {
    #[derive(serde::Deserialize)]
    struct Row {
        name: String,
        path: PathBuf,
    }
    let rows: Vec<Row> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(|r| App { name: r.name, path: r.path }).collect())
}

fn parse_volume(text: &str) -> Res<Volume> {
    let (level, muted) = text.split_once(',').unwrap_or((text, "false"));
    // Màn hình HDMI/DisplayPort thường trả "missing value".
    let level = level.trim().parse().map_err(|_| {
        "Thiết bị âm thanh đang dùng không cho chỉnh âm lượng từ máy tính".to_string()
    })?;
    Ok(Volume { level, muted: muted.trim() == "true" })
}

#[async_trait]
impl Platform for MacOs {
    fn name(&self) -> &'static str {
        "macOS"
    }
    fn supports(&self, _: Capability) -> bool {
        true
    }

    async fn installed_apps(&self) -> Res<Vec<App>> {
        tokio::task::spawn_blocking(|| {
            let mut found = Vec::new();
            for special in [
                "/System/Library/CoreServices/Finder.app",
                "/System/Cryptexes/App/System/Applications/Safari.app",
            ] {
                if Path::new(special).exists() {
                    found.extend(app_at(special.into()));
                }
            }
            scan(Path::new("/Applications"), 1, &mut found);
            if let Some(home) = std::env::var_os("HOME") {
                scan(&Path::new(&home).join("Applications"), 1, &mut found);
            }
            scan(Path::new("/System/Applications"), 1, &mut found);
            found
        })
        .await
        .map_err(|e| e.to_string())
    }

    async fn running_apps(&self) -> Res<Vec<App>> {
        parse_running(&run("/usr/bin/osascript", ["-l", "JavaScript", "-e", RUNNING_JS]).await?)
    }

    async fn open_app(&self, app: &App) -> Res<()> {
        run("/usr/bin/open", [OsStr::new("-a"), app.path.as_os_str()]).await.map(drop)
    }

    async fn quit_app(&self, app: &App) -> Res<bool> {
        let args = ["-l", "JavaScript", "-e", QUIT_JS].map(OsStr::new);
        run("/usr/bin/osascript", args.into_iter().chain([app.path.as_os_str()])).await?;
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_millis(400)).await;
            if !self.running_apps().await?.iter().any(|a| a.path == app.path) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn open_url(&self, url: &Url) -> Res<()> {
        run("/usr/bin/open", [url.as_str()]).await.map(drop)
    }

    async fn volume(&self) -> Res<Volume> {
        let script = "set v to (get volume settings)\n\
            return ((output volume of v) as text) & \",\" & ((output muted of v) as text)";
        parse_volume(&run("/usr/bin/osascript", ["-e", script]).await?)
    }

    async fn set_volume(&self, level: u8) -> Res<()> {
        let script = format!("set volume output volume {}", level.min(100));
        run("/usr/bin/osascript", ["-e", &script]).await.map(drop)
    }

    async fn set_muted(&self, muted: bool) -> Res<()> {
        run("/usr/bin/osascript", ["-e", &format!("set volume output muted {muted}")]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_system_output() {
        assert_eq!(parse_volume("44,false").unwrap(), Volume { level: 44, muted: false });
        assert!(parse_volume("missing value,missing value").is_err());
        let apps = parse_running(r#"[{"name":"Ghi chú","path":"/System/Applications/Notes.app"}]"#).unwrap();
        assert_eq!(apps[0].name, "Ghi chú");
    }

    #[test]
    fn scans_nested_bundles_but_not_inside_them() {
        let root = std::env::temp_dir().join(format!("oi-scan-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Zalo.app/Contents/Helper.app")).unwrap();
        std::fs::create_dir_all(root.join("Utilities/Terminal.app")).unwrap();
        let mut found = Vec::new();
        scan(&root, 1, &mut found);
        let mut names: Vec<_> = found.iter().map(|a| a.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Terminal", "Zalo"]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
