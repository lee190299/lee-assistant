//! Công cụ AI được gọi. Mỗi lệnh đi qua hai bước: `plan` (hiểu rõ sẽ làm gì trên
//! đối tượng nào) rồi `perform`. Hộp xác nhận hiển thị kết quả của `plan`, nên
//! người dùng duyệt đúng việc sẽ xảy ra chứ không phải lời AI kể lại.
use crate::apps::{find_app, normalize, App, Match};
use crate::consent;
use crate::home::{self, Home, Order};
use crate::platform::{Capability, Platform, Res};
use crate::sight::{self, Brain};
use crate::screen::{Screen, TargetVerification, UiNode, UiSnapshot, WindowInfo};
use serde_json::{json, Value};
use std::{sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, time::Duration};
use tokio::time::{sleep, Instant};
use url::Url;

const SHOWN: usize = 110;
/// Điểm ảnh mỗi giây khi tự cuộn cho người dùng đọc.
const READING_SPEED: f64 = 55.0;

#[derive(Debug, Clone)]
pub enum Action {
    OpenApp(App),
    QuitApp(App),
    OpenUrl { url: Url, label: String },
    SetVolume(u8),
    SetMuted(bool),
    Status,
    ReadScreen,
    Click { app: WindowInfo, node: UiNode, double: bool },
    TypeText { app: WindowInfo, node: Option<UiNode>, text: String, replace: bool, enter: bool },
    Keys { app: WindowInfo, combo: String },
    Scroll { app: WindowInfo, at: (i32, i32), direction: String, pixels: i32, duration: Duration, steady: bool },
    ScrollToEdge { app: WindowInfo, top: bool },
    /// Nhìn ảnh rồi tự thao tác nhiều bước. Chạy nền, xem `by_sight`.
    BySight { app: WindowInfo, goal: String, limit: Duration },
    WaitFor { text: String, gone: bool, limit: Duration },
    SwitchTab { app: WindowInfo, name: String },
    HomeList,
    Home(Order),
}

/// Việc đã hiểu rõ, kèm quyết định có phải hỏi người dùng hay không.
#[derive(Debug, Clone)]
pub struct Plan {
    pub action: Action,
    pub ask: bool,
}

fn app_name(w: &WindowInfo) -> &str {
    w.process_name.trim_end_matches(".exe")
}

fn short(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max { flat } else { format!("{}…", flat.chars().take(max).collect::<String>()) }
}

impl Action {
    pub fn label(&self) -> String {
        match self {
            Action::OpenApp(a) => format!("Mở {}", a.name),
            Action::QuitApp(a) => format!("Thoát {}", a.name),
            Action::OpenUrl { label, .. } => label.clone(),
            Action::SetVolume(v) => format!("Đặt âm lượng {v}%"),
            Action::SetMuted(true) => "Tắt tiếng".into(),
            Action::SetMuted(false) => "Bật tiếng".into(),
            Action::Status => "Xem trạng thái máy".into(),
            Action::ReadScreen => "Đọc cửa sổ đang mở".into(),
            Action::Click { app, node, .. } => {
                let name = [Some(node.name.as_str()), node.help.as_deref()].into_iter().flatten().find(|n| !n.trim().is_empty());
                match name {
                    Some(n) => format!("Bấm “{}” trong {}", short(n, 60), app_name(app)),
                    None => format!("Bấm một nút không có tên trong {}", app_name(app)),
                }
            }
            // Người dùng phải thấy đúng nội dung sắp gửi, nên cho dài.
            Action::TypeText { app, text, enter, .. } => format!(
                "Nhập “{}”{} trong {}", short(text, 400), if *enter { " rồi nhấn Enter" } else { "" }, app_name(app)
            ),
            Action::Keys { app, combo } => format!("Nhấn {} trong {}", consent::real_keys(combo), app_name(app)),
            Action::Scroll { app, .. } | Action::ScrollToEdge { app, .. } => format!("Cuộn {}", app_name(app)),
            Action::BySight { app, goal, limit } => format!(
                "Tự điều khiển {} tối đa {} phút để: {}", app_name(app), limit.as_secs() / 60, short(goal, 200)
            ),
            Action::WaitFor { text, gone, .. } => format!("Chờ “{}” {}", short(text, 40), if *gone { "biến mất" } else { "xuất hiện" }),
            Action::HomeList => "Xem thiết bị trong nhà".into(),
            Action::Home(order) => order.label(),
            Action::SwitchTab { name, .. } => format!("Chuyển sang tab “{}”", short(name, 40)),
        }
    }
}

#[derive(Clone)]
pub struct Toolbox {
    platform: Arc<dyn Platform>,
    screen: Arc<dyn Screen>,
    /// Lần đọc màn hình gần nhất; mã nút (e1, e2...) chỉ đúng với lần này.
    seen: Arc<Mutex<Option<UiSnapshot>>>,
    brain: Option<Arc<dyn Brain>>,
    /// Vòng nhìn và làm đang giữ chuột phím.
    busy: Arc<AtomicBool>,
    home: Option<Arc<Home>>,
}

impl Toolbox {
    pub fn new(platform: Arc<dyn Platform>, screen: Arc<dyn Screen>) -> Self {
        Self { platform, screen, seen: Arc::default(), brain: None, busy: Arc::default(), home: None }
    }

    pub fn with_brain(mut self, brain: Arc<dyn Brain>) -> Self {
        self.brain = Some(brain);
        self
    }

    pub fn with_home(mut self, home: Option<Arc<Home>>) -> Self {
        self.home = home;
        self
    }

    pub fn home(&self) -> Option<&Arc<Home>> {
        self.home.as_ref()
    }

    pub fn platform_name(&self) -> &'static str {
        self.platform.name()
    }

    pub async fn installed_apps(&self) -> Vec<App> {
        self.platform.installed_apps().await.unwrap_or_default()
    }

    /// Trình duyệt đang ở trên cùng và con trỏ không nằm trong ô nhập chữ.
    pub async fn in_web_page(&self) -> bool {
        let Ok(front) = self.front().await else { return false };
        let typing = self.screen.focused().await.ok().flatten().is_some_and(|n| n.role == "edit");
        consent::is_browser(&front) && !typing
    }

    pub fn declarations(&self) -> Vec<Value> {
        let text = |d: &str| json!({"type": "STRING", "description": d});
        let tool = |name: &str, description: &str, props: Value, required: &[&str]| {
            let mut t = json!({"name": name, "description": description});
            if props.as_object().is_some_and(|p| !p.is_empty()) {
                t["parameters"] = json!({"type": "OBJECT", "properties": props, "required": required});
            }
            t
        };
        let mut list = Vec::new();
        if self.platform.supports(Capability::Apps) {
            let name = "Tên ứng dụng như người dùng gọi, ví dụ: Zalo, ghi chú, trình duyệt";
            list.push(tool("open_app", "Mở hoặc chuyển sang một ứng dụng trên máy", json!({"name": text(name)}), &["name"]));
            list.push(tool("quit_app", "Thoát một ứng dụng đang chạy. App tự hiện hộp xác nhận, không cần hỏi lại bằng lời", json!({"name": text(name)}), &["name"]));
        }
        if self.platform.supports(Capability::Url) {
            list.push(tool("open_url", "Mở một trang web bằng trình duyệt mặc định", json!({"url": text("Địa chỉ đầy đủ, bắt đầu bằng https://")}), &["url"]));
            list.push(tool("search_web", "Mở trang kết quả tìm kiếm", json!({
                "query": text("Nội dung cần tìm"),
                "site": {"type": "STRING", "enum": ["google", "youtube", "maps"], "description": "Mặc định là google"}
            }), &["query"]));
        }
        if self.platform.supports(Capability::Volume) {
            list.push(tool("set_volume", "Chỉnh âm lượng. Dùng level cho mức cụ thể, change để tăng hoặc giảm", json!({
                "level": {"type": "INTEGER", "description": "0 đến 100"},
                "change": {"type": "INTEGER", "description": "Số cộng thêm, âm để giảm. 'Nhỏ bớt' là -15"}
            }), &[]));
            list.push(tool("set_muted", "Tắt hoặc bật tiếng máy", json!({"muted": {"type": "BOOLEAN"}}), &["muted"]));
        }
        if self.platform.supports(Capability::Screen) {
            let id = "Mã nút trong lần đọc màn hình mới nhất, ví dụ e12";
            let name = "Tên đúng như trên màn hình của nút đó";
            list.push(tool("read_screen", "Đọc các nút, ô nhập và chữ trong cửa sổ trên cùng. Gọi trước khi bấm hoặc gõ", json!({}), &[]));
            list.push(tool("click", "Bấm một nút, dòng, liên kết hoặc ô. Trả về màn hình mới", json!({
                "id": text(id), "name": text(name),
                "double": {"type": "BOOLEAN", "description": "true để bấm đúp, như khi mở tệp trong Finder"}
            }), &["id", "name"]));
            list.push(tool("type_text", "Nhập chữ vào ô. Trả về màn hình mới", json!({
                "text": text("Chữ cần nhập, tiếng Việt có dấu đầy đủ"),
                "id": text("Mã ô cần nhập. Bỏ trống để nhập vào ô đang có con trỏ"),
                "name": text("Tên của ô đó, để kiểm tra mã còn đúng"),
                "replace": {"type": "BOOLEAN", "description": "true để thay toàn bộ nội dung cũ"},
                "press_enter": {"type": "BOOLEAN", "description": "true để nhấn Enter sau khi nhập, như khi tìm kiếm hoặc gửi tin"}
            }), &["text"]));
            list.push(tool("press_keys", "Nhấn phím hoặc phím tắt. Trả về màn hình mới", json!({"keys": text("Ví dụ: enter, escape, cmd+t trên Mac, ctrl+t trên Windows")}), &["keys"]));
            list.push(tool("scroll", "Cuộn cửa sổ thật êm. Không trả về màn hình; gọi read_screen nếu cần bấm tiếp", json!({
                "direction": {"type": "STRING", "enum": ["up", "down", "left", "right"]},
                "amount": {"type": "STRING", "enum": ["little", "half", "page", "edge"], "description": "Mặc định half. edge là lên đầu hoặc xuống cuối trang"},
                "seconds": {"type": "INTEGER", "description": "Tự cuộn chậm liên tục trong chừng này giây để người dùng đọc, tối đa 120. Bỏ qua amount"},
                "id": text("Mã vùng cần cuộn, bỏ trống để cuộn giữa cửa sổ")
            }), &["direction"]));
            list.push(tool("wait_for", "Chờ một chữ xuất hiện hoặc biến mất, thay vì đọc màn hình liên tục", json!({
                "text": text("Chữ cần chờ"),
                "gone": {"type": "BOOLEAN", "description": "true để chờ chữ đó biến mất"},
                "seconds": {"type": "INTEGER", "description": "Tối đa 20"}
            }), &["text"]));
            list.push(tool("switch_tab", "Chuyển sang một tab trình duyệt đang mở", json!({"name": text("Tên tab hoặc trang web")}), &["name"]));
            if self.brain.is_some() {
                list.push(tool("work_by_sight", "Nhìn ảnh cửa sổ rồi tự thao tác nhiều bước. Dùng để chơi game, và cho app mà read_screen không thấy nút. Phải mở sẵn game hoặc app trước. Chạy nền, xong sẽ có thông báo", json!({
                    "goal": text("Mục tiêu và luật chơi cần nhớ, viết đủ ý, ví dụ: chơi 2048, dồn ô lớn vào góc dưới trái, chơi tới khi thua"),
                    "minutes": {"type": "INTEGER", "description": "1 đến 15, mặc định 5"}
                }), &["goal"]));
                list.push(tool("stop_by_sight", "Dừng việc work_by_sight đang chạy", json!({}), &[]));
            }
        }
        if !list.is_empty() {
            list.push(tool("get_status", "Xem ứng dụng đang chạy và âm lượng hiện tại", json!({}), &[]));
        }
        if self.home.is_some() {
            list.push(tool("home_list", "Xem các thiết bị thông minh trong nhà, theo phòng, kèm trạng thái", json!({}), &[]));
            list.push(tool("home_control", "Điều khiển thiết bị trong nhà: đèn, quạt, điều hoà, rèm, khoá, tivi, robot hút bụi, ngữ cảnh", json!({
                "device": text("Tên như người dùng gọi (đèn phòng khách, hết đèn) hoặc mã trong home_list (light.den_ban)"),
                "action": {"type": "STRING", "enum": home::ACTIONS},
                "value": {"type": "INTEGER", "description": "Cho brightness, speed, position: 0 đến 100. Cho temperature: độ C"}
            }), &["device", "action"]));
        }
        list
    }

    /// Đảm bảo được phép đọc cửa sổ trên cùng và cửa sổ đó không phải app giữ mật khẩu.
    async fn front(&self) -> Res<WindowInfo> {
        if !self.platform.supports(Capability::Screen) {
            return Err("Máy này chưa hỗ trợ việc đó".into());
        }
        if self.busy.load(Ordering::Relaxed) {
            return Err("Đang tự điều khiển cửa sổ. Hãy gọi stop_by_sight trước nếu người dùng muốn làm việc khác".into());
        }
        if !self.screen.has_access() {
            self.screen.request_access();
            return Err("Chưa có quyền Trợ năng. Nhờ người dùng mở Cài đặt của Lee, mục Quyền trên máy, rồi làm theo các bước ở đó".into());
        }
        let front = self.screen.front().await?;
        if consent::is_private(&front) {
            return Err(format!("{} là app giữ mật khẩu nên không được đọc hay điều khiển", app_name(&front)));
        }
        Ok(front)
    }

    async fn look(&self, window: isize) -> Res<UiSnapshot> {
        let mut snapshot = self.screen.snapshot(window).await?;
        // Chrome, Zalo và các app web chỉ dựng danh sách nút sau khi được hỏi lần đầu.
        for _ in 0..3 {
            if !snapshot.is_sparse {
                break;
            }
            sleep(Duration::from_millis(450)).await;
            let again = self.screen.snapshot(window).await?;
            if again.nodes.len() >= snapshot.nodes.len() {
                snapshot = again;
            }
        }
        *self.seen.lock().unwrap() = Some(snapshot.clone());
        Ok(snapshot)
    }

    fn show(&self, snapshot: &UiSnapshot) -> String {
        let text = snapshot.to_compact_prompt(SHOWN);
        if snapshot.is_sparse && self.brain.is_some() {
            format!("{text}\nCửa sổ này gần như không công bố nút. Nếu cần thao tác, dùng work_by_sight.")
        } else {
            text
        }
    }

    /// Tìm nút theo mã trong lần đọc gần nhất. Mã cũ hoặc cửa sổ đã đổi thì từ chối, không đoán.
    fn node(&self, front: &WindowInfo, args: &Value) -> Res<UiNode> {
        let id = args["id"].as_str().unwrap_or_default().trim();
        let seen = self.seen.lock().unwrap();
        let snapshot = seen.as_ref().filter(|s| s.window.hwnd == front.hwnd)
            .ok_or("Cửa sổ đã đổi hoặc chưa đọc màn hình. Hãy gọi read_screen trước")?;
        let node = snapshot.nodes.iter().find(|n| n.id == id)
            .ok_or_else(|| format!("Không có mã {id}. Hãy gọi read_screen để lấy mã mới"))?;
        if let Some(name) = args["name"].as_str().map(normalize).filter(|n| !n.is_empty()) {
            let real = normalize(&node.name);
            if !real.is_empty() && !real.contains(&name) && !name.contains(&real) {
                return Err(format!("Mã {id} là “{}”, không phải tên bạn đưa. Hãy xem lại danh sách nút", short(&node.name, 60)));
            }
        }
        if node.is_protected {
            return Err("Đây là ô mật khẩu. Người dùng phải tự nhập".into());
        }
        if !node.is_enabled {
            return Err(format!("“{}” đang bị khoá, chưa bấm được", short(&node.name, 60)));
        }
        Ok(node.clone())
    }

    async fn refuse_password_box(&self) -> Res<Option<UiNode>> {
        let focused = self.screen.focused().await.unwrap_or(None);
        if focused.as_ref().is_some_and(|n| n.is_protected) {
            return Err("Con trỏ đang ở ô mật khẩu. Người dùng phải tự nhập".into());
        }
        Ok(focused)
    }

    pub async fn plan(&self, name: &str, args: &Value) -> Res<Plan> {
        let quiet = |action| Ok(Plan { action, ask: false });
        match name {
            "read_screen" => {
                self.front().await?;
                quiet(Action::ReadScreen)
            }
            "click" => {
                let app = self.front().await?;
                let node = self.node(&app, args)?;
                let ask = consent::click(&node).is_some();
                Ok(Plan { action: Action::Click { app, node, double: args["double"] == true }, ask })
            }
            "type_text" => {
                let app = self.front().await?;
                let text = args["text"].as_str().unwrap_or_default().to_string();
                let node = match args["id"].as_str().filter(|i| !i.trim().is_empty()) {
                    Some(_) => Some(self.node(&app, args)?),
                    None => None,
                };
                let (replace, enter) = (args["replace"] == true, args["press_enter"] == true);
                if text.is_empty() && !replace && !enter {
                    return Err("Thiếu nội dung cần nhập".into());
                }
                let focused = match &node {
                    Some(n) => Some(n.clone()),
                    None => self.refuse_password_box().await?,
                };
                let ask = (enter && consent::enter(&app, focused.as_ref())) || consent::paste(&app, &text);
                Ok(Plan { action: Action::TypeText { app, node, text, replace, enter }, ask })
            }
            "press_keys" => {
                let app = self.front().await?;
                let combo = consent::canonical_keys(args["keys"].as_str().unwrap_or_default());
                if combo.is_empty() {
                    return Err("Thiếu tên phím".into());
                }
                let ask = consent::keys(&app, &combo, self.refuse_password_box().await?.as_ref());
                Ok(Plan { action: Action::Keys { app, combo }, ask })
            }
            "scroll" => {
                let app = self.front().await?;
                let direction = args["direction"].as_str().filter(|d| ["up", "down", "left", "right"].contains(d))
                    .ok_or("Hướng cuộn phải là up, down, left hoặc right")?.to_string();
                let at = match args["id"].as_str().filter(|i| !i.trim().is_empty()) {
                    Some(_) => self.node(&app, args)?.center(),
                    None => app.rect.center(),
                };
                if let Some(seconds) = args["seconds"].as_f64().filter(|s| *s > 0.0) {
                    let duration = Duration::from_secs_f64(seconds.min(120.0));
                    let pixels = (duration.as_secs_f64() * READING_SPEED) as i32;
                    return quiet(Action::Scroll { app, at, direction, pixels, duration, steady: true });
                }
                let side = if matches!(direction.as_str(), "up" | "down") { app.rect.height() } else { app.rect.width() };
                let part = match args["amount"].as_str().unwrap_or("half") {
                    "edge" if direction == "up" || direction == "down" => {
                        return quiet(Action::ScrollToEdge { top: direction == "up", app });
                    }
                    "little" => 0.25,
                    "page" | "edge" => 0.85,
                    _ => 0.5,
                };
                let pixels = ((side as f64 * part) as i32).max(80);
                let duration = Duration::from_millis((260 + pixels as u64 / 3).min(650));
                quiet(Action::Scroll { app, at, direction, pixels, duration, steady: false })
            }
            "work_by_sight" => {
                let app = self.front().await?;
                if self.brain.is_none() {
                    return Err("Chưa có model nhìn ảnh".into());
                }
                if !self.screen.has_sight() {
                    self.screen.request_sight();
                    return Err("Chưa có quyền Ghi màn hình. Nhờ người dùng mở Cài đặt hệ thống, Quyền riêng tư & Bảo mật, Ghi màn hình, bật Lee rồi mở lại app".into());
                }
                let goal = args["goal"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or("Thiếu mục tiêu")?.to_string();
                let minutes = args["minutes"].as_f64().unwrap_or(5.0).clamp(1.0, 15.0) as u64;
                Ok(Plan { action: Action::BySight { app, goal, limit: Duration::from_secs(minutes * 60) }, ask: true })
            }
            "wait_for" => {
                self.front().await?;
                let text = args["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or("Thiếu chữ cần chờ")?.to_string();
                let limit = Duration::from_secs_f64(args["seconds"].as_f64().unwrap_or(10.0).clamp(1.0, 20.0));
                quiet(Action::WaitFor { text, gone: args["gone"] == true, limit })
            }
            "home_list" if self.home.is_some() => quiet(Action::HomeList),
            "home_control" => {
                let home = self.home.as_ref().ok_or("Chưa kết nối Home Assistant trong Cài đặt")?;
                let value = args["value"].as_f64().map(|v| v.round() as i64);
                let order = home.order(args["device"].as_str().unwrap_or_default(), args["action"].as_str().unwrap_or_default(), value).await?;
                let ask = order.ask();
                Ok(Plan { action: Action::Home(order), ask })
            }
            "switch_tab" => {
                let app = self.front().await?;
                let name = args["name"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or("Thiếu tên tab")?.to_string();
                quiet(Action::SwitchTab { app, name })
            }
            _ => {
                let action = self.plan_simple(name, args).await?;
                let ask = matches!(action, Action::QuitApp(_)); // có thể mất việc chưa lưu
                Ok(Plan { action, ask })
            }
        }
    }

    async fn plan_simple(&self, name: &str, args: &Value) -> Res<Action> {
        let need = |cap| {
            if self.platform.supports(cap) { Ok(()) } else { Err("Máy này chưa hỗ trợ việc đó".to_string()) }
        };
        let text = |key: &str| {
            args[key].as_str().map(str::trim).filter(|s| !s.is_empty())
                .ok_or_else(|| format!("Thiếu tham số {key}"))
        };
        match name {
            "open_app" => {
                need(Capability::Apps)?;
                let query = text("name")?;
                let app = pick(query, &self.platform.installed_apps().await?, "được cài trên máy")?;
                Ok(Action::OpenApp(app))
            }
            "quit_app" => {
                need(Capability::Apps)?;
                let query = text("name")?;
                let running = self.platform.running_apps().await?;
                // Tên đang chạy có thể đã dịch ("Ghi chú"); thử cả tên gốc của gói ("Notes").
                let by_bundle: Vec<App> = running.iter().map(|a| App {
                    name: a.path.file_stem().and_then(|s| s.to_str()).unwrap_or(&a.name).to_string(),
                    path: a.path.clone(),
                }).collect();
                let app = match find_app(query, &running) {
                    Match::Found(a) => a,
                    _ => pick(query, &by_bundle, "đang chạy")?,
                };
                Ok(Action::QuitApp(app))
            }
            "open_url" => {
                need(Capability::Url)?;
                let raw = text("url")?;
                let raw = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
                let url = Url::parse(&raw).map_err(|_| "Địa chỉ web không hợp lệ".to_string())?;
                if !matches!(url.scheme(), "http" | "https") {
                    return Err("Chỉ được mở địa chỉ http hoặc https".into());
                }
                let label = format!("Mở {}", url.host_str().unwrap_or("trang web"));
                Ok(Action::OpenUrl { url, label })
            }
            "search_web" => {
                need(Capability::Url)?;
                let query = text("query")?;
                let (site, base, key) = match args["site"].as_str().unwrap_or("google") {
                    "youtube" => ("YouTube", "https://www.youtube.com/results", "search_query"),
                    "maps" => ("Google Maps", "https://www.google.com/maps/search/?api=1", "query"),
                    _ => ("Google", "https://www.google.com/search", "q"),
                };
                let mut url = Url::parse(base).expect("địa chỉ cố định");
                url.query_pairs_mut().append_pair(key, query);
                Ok(Action::OpenUrl { url, label: format!("Tìm “{query}” trên {site}") })
            }
            "set_volume" => {
                need(Capability::Volume)?;
                let number = |key: &str| args[key].as_f64().map(|n| n.round() as i64);
                let target = match (number("level"), number("change")) {
                    (Some(level), _) => level,
                    (None, Some(change)) => i64::from(self.platform.volume().await?.level) + change,
                    _ => return Err("Cần level hoặc change".into()),
                };
                Ok(Action::SetVolume(target.clamp(0, 100) as u8))
            }
            "set_muted" => {
                need(Capability::Volume)?;
                Ok(Action::SetMuted(args["muted"].as_bool().ok_or("Thiếu tham số muted")?))
            }
            "get_status" => Ok(Action::Status),
            _ => Err(format!("Không có công cụ {name}")),
        }
    }

    pub async fn perform(&self, action: &Action) -> Res<String> {
        let p = &self.platform;
        match action {
            Action::OpenApp(app) => p.open_app(app).await.map(|_| format!("Đã mở {}", app.name)),
            Action::QuitApp(app) => p.quit_app(app).await.map(|gone| {
                if gone {
                    format!("Đã thoát {}", app.name)
                } else {
                    format!("{} vẫn còn mở, có thể đang hỏi lưu tài liệu", app.name)
                }
            }),
            Action::OpenUrl { url, .. } => p.open_url(url).await.map(|_| "Đã mở trong trình duyệt".into()),
            Action::SetVolume(level) => {
                p.set_volume(*level).await?;
                // Đọc lại: có loa nhận lệnh mà không đổi gì.
                Ok(format!("Âm lượng hiện là {}%", p.volume().await?.level))
            }
            Action::SetMuted(muted) => {
                p.set_muted(*muted).await?;
                Ok(if *muted { "Đã tắt tiếng" } else { "Đã bật tiếng" }.into())
            }
            Action::Status => {
                let apps: Vec<String> = p.running_apps().await?.into_iter().map(|a| a.name).collect();
                let volume = match p.volume().await {
                    Ok(v) if v.muted => "đang tắt tiếng".to_string(),
                    Ok(v) => format!("{}%", v.level),
                    Err(e) => e,
                };
                Ok(format!("Đang chạy: {}. Âm lượng: {volume}", apps.join(", ")))
            }
            Action::ReadScreen => {
                let front = self.front().await?;
                Ok(self.show(&self.look(front.hwnd).await?))
            }
            Action::Click { app, node, double } => {
                let node = &self.still(app, node).await?;
                self.screen.press(app.hwnd, node, *double).await?;
                self.after(app, format!("Đã bấm “{}”", short(&node.name, 60))).await
            }
            Action::TypeText { app, node, text, replace, enter } => {
                if let Some(node) = node {
                    let node = self.still(app, node).await?;
                    self.screen.focus(app.hwnd, &node).await?;
                }
                // Xét lại ngay trước khi gõ: con trỏ có thể đã nhảy sang ô mật khẩu.
                self.refuse_password_box().await?;
                if !text.is_empty() || *replace {
                    self.screen.insert_text(app.hwnd, text, *replace).await?;
                }
                if *enter {
                    sleep(Duration::from_millis(60)).await;
                    self.screen.keys(app.hwnd, "enter").await?;
                }
                self.after(app, format!("Đã nhập{}", if *enter { " và nhấn Enter" } else { "" })).await
            }
            Action::Keys { app, combo } => {
                self.screen.keys(app.hwnd, &consent::real_keys(combo)).await?;
                self.after(app, format!("Đã nhấn {}", consent::real_keys(combo))).await
            }
            Action::Scroll { app, at, direction, pixels, duration, steady } => {
                self.screen.scroll(app.hwnd, *at, direction, *pixels, *duration, *steady).await?;
                *self.seen.lock().unwrap() = None; // các nút đã dời chỗ
                Ok("Đã cuộn".into())
            }
            Action::ScrollToEdge { app, top } => {
                let key = match (cfg!(target_os = "macos"), top) {
                    (true, true) => "cmd+up",
                    (true, false) => "cmd+down",
                    (false, true) => "ctrl+home",
                    (false, false) => "ctrl+end",
                };
                self.screen.keys(app.hwnd, key).await?;
                *self.seen.lock().unwrap() = None;
                Ok(if *top { "Đã lên đầu trang" } else { "Đã xuống cuối trang" }.into())
            }
            Action::HomeList => self.home.as_ref().ok_or("Chưa kết nối Home Assistant")?.describe().await,
            Action::Home(order) => self.home.as_ref().ok_or("Chưa kết nối Home Assistant")?.run(order).await,
            Action::BySight { .. } => self.by_sight(action, &|_| {}).await,
            Action::WaitFor { text, gone, limit } => {
                let until = Instant::now() + *limit;
                let wanted = normalize(text);
                loop {
                    let front = self.front().await?;
                    let now = self.look(front.hwnd).await?;
                    let found = std::iter::once(now.window.title.as_str())
                        .chain(now.nodes.iter().flat_map(|n| [Some(n.name.as_str()), n.value.as_deref()]).flatten())
                        .any(|t| normalize(t).contains(&wanted));
                    if found != *gone {
                        return Ok(format!("Đã thấy điều kiện chờ.\n{}", self.show(&now)));
                    }
                    if Instant::now() >= until {
                        return Err(format!("Hết {} giây mà chữ “{text}” vẫn {}", limit.as_secs(), if *gone { "còn" } else { "chưa có" }));
                    }
                    sleep(Duration::from_millis(500)).await;
                }
            }
            Action::SwitchTab { app, name } => match self.screen.switch_tab(app.hwnd, name).await? {
                Some(title) => self.after(app, format!("Đã chuyển sang tab “{}”", short(&title, 60))).await,
                None => Err(format!("Không thấy tab “{name}” trong {}", app_name(app))),
            },
        }
    }
}

impl Toolbox {
    /// Chạy vòng nhìn và làm tới khi xong, hết giờ hoặc bị huỷ (bỏ future này).
    pub async fn by_sight(&self, action: &Action, progress: &(dyn Fn(String) + Send + Sync)) -> Res<String> {
        let (Action::BySight { app, goal, limit }, Some(brain)) = (action, &self.brain) else {
            return Err("Chưa có model nhìn ảnh".into());
        };
        struct Busy(Arc<AtomicBool>);
        impl Drop for Busy {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Relaxed);
            }
        }
        if self.busy.swap(true, Ordering::Relaxed) {
            return Err("Đang tự điều khiển một cửa sổ rồi".into());
        }
        let _busy = Busy(self.busy.clone());
        let task = sight::Task { app: app.clone(), goal: goal.clone(), limit: *limit };
        sight::run(self.screen.as_ref(), brain.as_ref(), &task, progress).await
    }

    /// Nút người dùng vừa duyệt phải còn đó ngay lúc bấm. Trả về bản mới nhất của nút.
    async fn still(&self, app: &WindowInfo, node: &UiNode) -> Res<UiNode> {
        if self.front().await?.hwnd != app.hwnd {
            return Err("Người dùng đã chuyển sang cửa sổ khác. Hãy gọi read_screen lại".into());
        }
        match self.screen.verify(node).await? {
            TargetVerification::Matched { .. } => return Ok(node.clone()),
            TargetVerification::ProtectedField { .. } => return Err("Đây là ô mật khẩu. Người dùng phải tự nhập".into()),
            _ => {}
        }
        // Phép kiểm tra nhanh chỉ đọc nhãn của chính nút. Zalo và trang web để chữ ở phần tử con,
        // nên nó báo "đã đổi" dù nút còn nguyên. Đọc lại cả cửa sổ rồi tìm đúng loại, đúng tên.
        let now = self.look(app.hwnd).await?;
        let (x, y) = node.center();
        let far = |n: &UiNode| (n.center().0 - x).abs() + (n.center().1 - y).abs();
        let mut same: Vec<&UiNode> = now.nodes.iter()
            .filter(|n| n.role == node.role && n.name == node.name && n.is_enabled && !n.is_protected).collect();
        same.sort_by_key(|n| far(n));
        match same.as_slice() {
            // Nút không tên chỉ nhận ra được qua vị trí.
            [near, ..] if far(near) <= if node.name.trim().is_empty() { 4 } else { 64 } => Ok((*near).clone()),
            [only] if !node.name.trim().is_empty() => Ok((*only).clone()),
            _ => Err("Nút đã đổi hoặc biến mất. Hãy gọi read_screen lại".into()),
        }
    }

    /// Chờ giao diện phản ứng rồi trả màn hình mới, để AI không phải gọi thêm một lượt.
    /// Việc đã làm xong rồi, nên đọc hỏng ở đây không được báo thành lỗi (AI sẽ làm lại lần nữa).
    async fn after(&self, app: &WindowInfo, done: String) -> Res<String> {
        let before = self.seen.lock().unwrap().take();
        let mut seen = None;
        for wait in [350, 500] {
            sleep(Duration::from_millis(wait)).await;
            let Ok(front) = self.front().await else { break };
            let Ok(now) = self.look(front.hwnd).await else { break };
            let changed = before.as_ref().is_none_or(|b| now.diff_from(b).is_some()) || front.hwnd != app.hwnd;
            seen = Some((now, changed));
            if changed {
                break;
            }
        }
        Ok(match seen {
            Some((now, true)) => format!("{done}. Màn hình bây giờ:\n{}", self.show(&now)),
            Some((now, false)) => format!("{done}, nhưng chưa thấy màn hình thay đổi:\n{}", self.show(&now)),
            None => format!("{done}. Chưa đọc lại được màn hình, hãy gọi read_screen"),
        })
    }
}

fn pick(query: &str, apps: &[App], place: &str) -> Res<App> {
    match find_app(query, apps) {
        Match::Found(app) => Ok(app),
        Match::Ambiguous(names) => Err(format!("Có nhiều ứng dụng khớp: {}. Hãy hỏi người dùng chọn cái nào", names.join(", "))),
        Match::Missing => Err(format!("Không thấy ứng dụng “{query}” {place}")),
    }
}
