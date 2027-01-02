//! Thiết bị trong nhà, qua Home Assistant của người dùng. Lệnh ngắn hiểu được ngay trên máy.
use crate::{apps::normalize, commands::{number, trim, Quick}, mind::{check_base_url, on_this_machine}, platform::Res};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, HashSet}, sync::{Mutex, RwLock}, time::Duration};

/// Loại thiết bị Lee điều khiển. Báo động, còi và van (có thể là gas) cố ý không có.
const DOMAINS: &[&str] = &["light", "switch", "input_boolean", "fan", "climate", "cover", "media_player", "vacuum", "humidifier", "lock", "scene", "script"];
pub const ACTIONS: &[&str] = &["on", "off", "open", "close", "stop", "brightness", "temperature", "speed", "position", "lock", "unlock", "run"];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub area: String,
    pub state: String,
    pub class: String,
    /// Độ sáng, nhiệt độ... để AI biết hiện trạng.
    pub detail: String,
}

impl Device {
    fn domain(&self) -> &str {
        self.id.split('.').next().unwrap_or_default()
    }

    fn status(&self) -> String {
        let state = match self.state.as_str() {
            "on" => "bật", "off" => "tắt", "open" => "mở", "closed" => "đóng", "opening" => "đang mở", "closing" => "đang đóng",
            "locked" => "đã khoá", "unlocked" => "không khoá", "playing" => "đang phát", "paused" => "tạm dừng", "idle" => "nghỉ",
            "docked" => "ở trạm sạc", "cleaning" => "đang hút bụi", "returning" => "đang về trạm", "cool" => "làm mát", "heat" => "sưởi",
            "heat_cool" | "auto" => "tự động", "dry" => "hút ẩm", "fan_only" => "chỉ quạt", "unavailable" => "mất kết nối", "unknown" => "không rõ",
            other => other,
        };
        if self.detail.is_empty() { state.into() } else { format!("{state}, {}", self.detail) }
    }
}

/// Lệnh Home Assistant tương ứng, hoặc `None` nếu loại thiết bị này không làm được.
fn service(domain: &str, action: &str, value: Option<i64>) -> Option<(&'static str, Value)> {
    let plain = |s| Some((s, json!({})));
    let percent = || value.filter(|v| (0..=100).contains(v));
    match (domain, action) {
        ("scene" | "script", "on" | "run") => plain("turn_on"),
        ("scene" | "script", _) => None,
        ("cover", "on" | "open") => plain("open_cover"),
        ("cover", "off" | "close") => plain("close_cover"),
        ("cover", "stop") => plain("stop_cover"),
        ("cover", "position") => percent().map(|v| ("set_cover_position", json!({"position": v}))),
        ("lock", "lock") => plain("lock"),
        ("lock", "unlock") => plain("unlock"),
        ("lock" | "cover", _) => None,
        ("vacuum", "on") => plain("start"),
        ("vacuum", "off") => plain("return_to_base"),
        ("vacuum", "stop") => plain("stop"),
        ("vacuum", _) => None,
        (_, "on") => plain("turn_on"),
        (_, "off") => plain("turn_off"),
        ("media_player", "stop") => plain("media_stop"),
        ("light", "brightness") => percent().map(|v| ("turn_on", json!({"brightness_pct": v}))),
        ("fan", "speed") => percent().map(|v| ("set_percentage", json!({"percentage": v}))),
        ("climate", "temperature") => value.filter(|v| (10..=35).contains(v)).map(|v| ("set_temperature", json!({"temperature": v}))),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub devices: Vec<Device>,
    pub action: String,
    pub value: Option<i64>,
}

impl Order {
    pub fn label(&self) -> String {
        let v = self.value.unwrap_or_default();
        // Với rèm và cửa, "bật" nghĩa là mở; với ngữ cảnh là chạy.
        let all = |domain: &str| self.devices.iter().all(|d| d.domain() == domain);
        let action = match self.action.as_str() {
            "on" if all("cover") => "open",
            "off" if all("cover") => "close",
            "on" if all("scene") || all("script") => "run",
            other => other,
        };
        let (verb, tail) = match action {
            "on" => ("Bật", String::new()), "off" => ("Tắt", String::new()),
            "open" => ("Mở", String::new()), "close" => ("Đóng", String::new()), "stop" => ("Dừng", String::new()),
            "lock" => ("Khoá", String::new()), "unlock" => ("Mở khoá", String::new()), "run" => ("Chạy", String::new()),
            "temperature" => ("Chỉnh", format!(" về {v}°C")),
            "brightness" => ("Chỉnh", format!(" sáng {v}%")),
            "speed" => ("Chỉnh", format!(" chạy {v}%")),
            _ => ("Chỉnh", format!(" ở {v}%")),
        };
        let names: Vec<String> = self.devices.iter().take(6)
            .map(|d| if d.area.is_empty() || normalize(&d.name).contains(&normalize(&d.area)) { d.name.clone() } else { format!("{} ({})", d.name, d.area) }).collect();
        let more = self.devices.len().saturating_sub(6);
        format!("{verb} {}{}{tail}", names.join(", "), if more > 0 { format!(" và {more} thiết bị khác") } else { String::new() })
    }

    /// Việc mà nghe nhầm thì nguy hiểm: mở khoá, mở cửa ra vào, bật đồ toả nhiệt, chạy kịch bản không rõ làm gì.
    pub fn ask(&self) -> bool {
        self.devices.iter().any(|d| {
            let name = format!(" {} ", normalize(&d.name));
            let has = |words: &[&str]| words.iter().any(|w| name.contains(&format!(" {w} ")));
            match (d.domain(), self.action.as_str()) {
                (_, "unlock") | ("script", _) => true,
                ("cover", "on" | "open" | "position") => matches!(d.class.as_str(), "garage" | "door" | "gate")
                    || has(&["cong", "cua cuon", "cua chinh", "cua ra vao", "gara", "garage", "gate", "door"]),
                ("switch" | "input_boolean" | "climate", "on") =>
                    has(&["bep", "lo", "lo suoi", "nong lanh", "ban ui", "ban la", "am sieu toc", "noi", "may suoi", "suoi", "oven", "stove", "heater", "iron", "kettle", "khoa", "cong", "cua"]),
                _ => false,
            }
        })
    }
}

/// Cách gọi thông thường của từng loại.
const KINDS: &[(&str, &[&str])] = &[
    ("bong den", &["light", "switch"]), ("den", &["light", "switch"]), ("quat", &["fan", "switch"]),
    ("dieu hoa", &["climate", "switch"]), ("may lanh", &["climate", "switch"]), ("may dieu hoa", &["climate", "switch"]),
    ("rem cua", &["cover"]), ("rem", &["cover"]), ("man cua", &["cover"]), ("man", &["cover"]), ("cua cuon", &["cover"]), ("cua", &["cover", "lock"]), ("cong", &["cover", "lock"]),
    ("ti vi", &["media_player", "switch"]), ("tivi", &["media_player", "switch"]), ("tv", &["media_player", "switch"]), ("loa", &["media_player"]),
    ("robot hut bui", &["vacuum"]), ("may hut bui", &["vacuum"]), ("may hut am", &["humidifier"]), ("may tao am", &["humidifier"]),
    ("o cam", &["switch"]), ("cong tac", &["switch"]), ("ngu canh", &["scene"]), ("che do", &["scene"]),
];

#[derive(Debug, PartialEq)]
pub enum Found {
    These(Vec<Device>),
    Many(Vec<String>),
    Nothing,
}

fn words(text: &str) -> HashSet<String> {
    normalize(text).split(' ').filter(|w| !w.is_empty() && !["o", "trong", "tai", "cai", "chiec"].contains(w)).map(String::from).collect()
}

/// Tìm thiết bị theo lời nói: tên riêng, "đèn phòng khách" (mọi đèn trong phòng), "hết đèn".
pub fn find(query: &str, action: &str, value: Option<i64>, devices: &[Device]) -> Found {
    if let Some(d) = devices.iter().find(|d| d.id == query.trim()) {
        return Found::These(vec![d.clone()]);
    }
    let mut q = normalize(query);
    let mut all = false;
    for p in ["tat ca cac ", "tat ca ", "het cac ", "het ", "toan bo ", "moi ", "cac "] {
        if let Some(rest) = q.strip_prefix(p) { (q, all) = (rest.to_string(), true); break; }
    }
    for p in [" tat ca", " het"] {
        if let Some(rest) = q.strip_suffix(p) { (q, all) = (rest.to_string(), true); break; }
    }
    if q.is_empty() {
        return Found::Nothing;
    }
    let able: Vec<&Device> = devices.iter().filter(|d| service(d.domain(), action, value).is_some()).collect();
    let give = |v: Vec<&Device>| Found::These(v.into_iter().cloned().collect());

    let exact: Vec<&Device> = able.iter().copied().filter(|d| normalize(&d.name) == q || normalize(&format!("{} {}", d.name, d.area)) == q).collect();
    if exact.len() == 1 {
        return give(exact);
    }
    let kind = KINDS.iter().filter(|(k, _)| q == *k || q.starts_with(&format!("{k} "))).max_by_key(|(k, _)| k.len());
    let full = words(&q);
    let rest = kind.map(|(k, _)| words(&q[k.len()..]));
    let of_kind = |d: &Device| kind.is_some_and(|(k, domains)| {
        let first = domains[0] == d.domain();
        // Công tắc chỉ là "đèn" khi tên nó nói vậy.
        domains.contains(&d.domain()) && (first || d.domain() != "switch" || normalize(&d.name).contains(k))
    });
    let hits: Vec<&Device> = able.iter().copied().filter(|d| {
        let own: HashSet<String> = words(&format!("{} {}", d.name, d.area));
        full.is_subset(&own) || (of_kind(d) && rest.as_ref().is_some_and(|r| r.is_subset(&own)))
    }).collect();
    match hits.len() {
        0 => Found::Nothing,
        1 => give(hits),
        _ if all => give(hits),
        _ => {
            // "đèn phòng khách" là mọi đèn trong phòng đó.
            let room: Vec<&Device> = hits.iter().copied().filter(|d| !d.area.is_empty() && rest.as_ref().is_some_and(|r| !r.is_empty() && *r == words(&d.area)) && of_kind(d)).collect();
            if !room.is_empty() { give(room) } else { Found::Many(hits.iter().take(6).map(|d| d.name.clone()).collect()) }
        }
    }
}

/// Lệnh ngắn về thiết bị, chỉ khi chắc chắn là thiết bị nào.
pub fn quick(heard: &str, devices: &[Device]) -> Option<Quick> {
    if devices.is_empty() {
        return None;
    }
    let s = trim(&normalize(heard));
    let verbs = [
        ("mo khoa ", "unlock"), ("khoa ", "lock"), ("keo ", ""), ("bat ", "on"), ("mo ", "on"), ("tat ", "off"), ("dong ", "off"), ("ha ", "off"),
        ("cho ", "set"), ("de ", "set"), ("chinh ", "set"), ("dat ", "set"), ("tang ", "set"), ("giam ", "set"), ("dung ", "stop"), ("chay ", "run"),
    ];
    let (mut rest, mut action) = verbs.iter().find_map(|(v, a)| s.strip_prefix(v).map(|r| (r.to_string(), *a))).unwrap_or((s.clone(), "set"));
    if action.is_empty() {
        // "kéo rèm lên", "kéo rèm xuống"
        (rest, action) = if let Some(r) = rest.strip_suffix(" len") { (r.into(), "open") } else { (rest.strip_suffix(" xuong")?.to_string(), "close") };
    }
    if action == "on" {
        rest = rest.strip_suffix(" len").unwrap_or(&rest).to_string();
    }
    // Con số ở cuối: "26 độ", "ba mươi phần trăm".
    let mut value = None;
    for (unit, temp) in [(" do", true), (" do c", true), (" phan tram", false)] {
        if let Some(head) = rest.strip_suffix(unit).map(String::from) {
            let parts: Vec<&str> = head.split(' ').collect();
            let (n, at) = (1..=3.min(parts.len() - 1)).rev().find_map(|k| number(&parts[parts.len() - k..].join(" ")).map(|n| (n, parts.len() - k)))?;
            value = Some((n, temp));
            rest = parts[..at].join(" ");
            for tail in [" xuong con", " xuong", " len", " con", " ve", " sang", " o muc"] {
                if let Some(r) = rest.strip_suffix(tail) { rest = r.into(); break; }
            }
        }
    }
    let tries: &[&str] = match (action, value) {
        ("set" | "on", Some((_, true))) => &["temperature"],
        ("set" | "on", Some((_, false))) => &["brightness", "speed", "position"],
        (_, Some(_)) | ("set", None) => return None,
        (a, None) => &[match a { "unlock" => "unlock", "lock" => "lock", "on" => "on", "off" => "off", "stop" => "stop", "open" => "open", "close" => "close", _ => "run" }],
    };
    let value = value.map(|(n, _)| n);
    tries.iter().find_map(|a| match find(&rest, a, value, devices) {
        Found::These(_) => Some(Quick { tool: "home_control", args: json!({"device": rest, "action": a, "value": value}), in_page: false }),
        _ => None,
    })
}

pub struct Home {
    http: reqwest::Client,
    base: String,
    token: String,
    devices: RwLock<Vec<Device>>,
    /// Người dùng không phải quản trị viên thì Home Assistant không cho hỏi tên phòng.
    no_areas: Mutex<bool>,
}

/// Hỏi một lần lấy cả tên phòng, thứ mà /api/states không có.
const ROOMS: &str = "{% set ns = namespace(r={}) %}{% for s in states %}{% if s.domain in DOMAINS and not is_hidden_entity(s.entity_id) %}{% set ns.r = dict(ns.r, **{s.entity_id: area_name(s.entity_id) or ''}) %}{% endif %}{% endfor %}{{ ns.r | tojson }}";

impl Home {
    pub fn new(base: &str, token: &str) -> Res<Self> {
        let base = base.trim().trim_end_matches('/').to_string();
        check_base_url(&base).map_err(|_| "Địa chỉ Home Assistant chưa đúng. Ví dụ: http://homeassistant.local:8123. Nếu truy cập từ ngoài nhà thì phải là https://".to_string())?;
        if base.is_empty() || token.trim().is_empty() {
            return Err("Cần cả địa chỉ và mã truy cập Home Assistant".into());
        }
        let mut http = reqwest::Client::builder().connect_timeout(Duration::from_secs(4)).timeout(Duration::from_secs(12)).redirect(reqwest::redirect::Policy::none());
        if url::Url::parse(&base).is_ok_and(|u| on_this_machine(&u)) {
            http = http.no_proxy();
        }
        Ok(Self { http: http.build().map_err(|e| e.to_string())?, base, token: token.trim().into(), devices: RwLock::default(), no_areas: Mutex::default() })
    }

    /// Danh sách từ lần hỏi gần nhất.
    pub fn devices(&self) -> Vec<Device> {
        self.devices.read().unwrap().clone()
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Res<String> {
        let mut request = self.http.request(method, format!("{}{path}", self.base)).bearer_auth(&self.token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let reply = request.send().await.map_err(|e| {
            if e.is_timeout() { "Home Assistant trả lời quá lâu" } else { "Không kết nối được tới Home Assistant. Hãy kiểm tra địa chỉ, và máy có cùng mạng với nó không" }.to_string()
        })?;
        let status = reply.status();
        let text = reply.text().await.unwrap_or_default();
        match status {
            s if s.is_success() => Ok(text),
            StatusCode::UNAUTHORIZED => Err("Home Assistant từ chối mã truy cập".into()),
            s if s.is_redirection() => Err("Địa chỉ Home Assistant bị chuyển hướng. Hãy nhập đúng địa chỉ cuối cùng".into()),
            s => {
                let why = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["message"].as_str().map(String::from)).unwrap_or_default();
                Err(format!("Home Assistant báo lỗi {}. {}", s.as_u16(), why.chars().take(160).collect::<String>()))
            }
        }
    }

    pub async fn refresh(&self) -> Res<Vec<Device>> {
        let states: Vec<Value> = serde_json::from_str(&self.call(Method::GET, "/api/states", None).await?)
            .map_err(|_| "Địa chỉ này không phải Home Assistant".to_string())?;
        let mut rooms: Option<BTreeMap<String, String>> = None;
        if !*self.no_areas.lock().unwrap() {
            let template = ROOMS.replace("DOMAINS", &json!(DOMAINS).to_string());
            match self.call(Method::POST, "/api/template", Some(json!({"template": template}))).await {
                Ok(text) => rooms = serde_json::from_str(&text).ok(),
                Err(_) => *self.no_areas.lock().unwrap() = true,
            }
        }
        let list: Vec<Device> = states.iter().filter_map(|s| {
            let id = s["entity_id"].as_str()?.to_string();
            let a = &s["attributes"];
            // Có danh sách phòng thì nó cũng đã bỏ các thiết bị người dùng ẩn đi.
            let area = match &rooms {
                Some(r) => r.get(&id)?.clone(),
                None => String::new(),
            };
            let d = Device {
                name: a["friendly_name"].as_str().unwrap_or(&id).to_string(),
                state: s["state"].as_str().unwrap_or("unknown").into(),
                class: a["device_class"].as_str().unwrap_or_default().into(),
                detail: if let Some(b) = a["brightness"].as_f64() { format!("{:.0}%", b / 2.55) }
                    else if let Some(t) = a["temperature"].as_f64() { format!("đặt {t}°C") }
                    else if let Some(p) = a["percentage"].as_f64() { format!("{p:.0}%") }
                    else if let Some(p) = a["current_position"].as_f64() { format!("{p:.0}%") } else { String::new() },
                area, id,
            };
            DOMAINS.contains(&d.domain()).then_some(d)
        }).collect();
        *self.devices.write().unwrap() = list.clone();
        Ok(list)
    }

    pub async fn describe(&self) -> Res<String> {
        let list = self.refresh().await?;
        if list.is_empty() {
            return Ok("Home Assistant chưa có thiết bị nào điều khiển được".into());
        }
        let mut rooms: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for d in list.iter().take(150) {
            rooms.entry(if d.area.is_empty() { "Chưa xếp phòng" } else { &d.area }).or_default()
                .push(format!("  {} [{}]: {}", d.name, d.id, d.status()));
        }
        Ok(format!("Có {} thiết bị:\n{}", list.len(), rooms.into_iter().map(|(r, v)| format!("{r}\n{}", v.join("\n"))).collect::<Vec<_>>().join("\n")))
    }

    pub async fn order(&self, device: &str, action: &str, value: Option<i64>) -> Res<Order> {
        if !ACTIONS.contains(&action) {
            return Err(format!("Không có việc “{action}”"));
        }
        if device.trim().is_empty() {
            return Err("Thiếu tên thiết bị".into());
        }
        let mut list = self.devices();
        if list.is_empty() {
            list = self.refresh().await?;
        }
        match find(device, action, value, &list) {
            Found::These(devices) => {
                if devices.iter().all(|d| d.state == "unavailable") {
                    return Err(format!("{} đang mất kết nối", devices[0].name));
                }
                if devices.iter().any(|d| service(d.domain(), action, value).is_none()) {
                    return Err(format!("{} không làm được việc này, hoặc thiếu con số hợp lệ", devices[0].name));
                }
                Ok(Order { devices, action: action.into(), value })
            }
            Found::Many(names) => Err(format!("Có nhiều thiết bị khớp: {}. Hãy hỏi người dùng chọn cái nào", names.join(", "))),
            Found::Nothing => Err(format!("Không thấy thiết bị “{device}” làm được việc này. Gọi home_list để xem tên đúng")),
        }
    }

    pub async fn run(&self, order: &Order) -> Res<String> {
        let mut by: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for d in &order.devices {
            by.entry(d.domain()).or_default().push(&d.id);
        }
        for (domain, ids) in &by {
            if order.action == "temperature" {
                // Đặt nhiệt độ không tự bật điều hoà.
                let off: Vec<&str> = order.devices.iter().filter(|d| d.state == "off" && d.domain() == *domain).map(|d| d.id.as_str()).collect();
                if !off.is_empty() {
                    self.call(Method::POST, &format!("/api/services/{domain}/turn_on"), Some(json!({"entity_id": off}))).await?;
                }
            }
            let (service, mut data) = service(domain, &order.action, order.value).ok_or("Thiết bị này không làm được việc đó")?;
            data["entity_id"] = json!(ids);
            self.call(Method::POST, &format!("/api/services/{domain}/{service}"), Some(data)).await?;
        }
        if by.keys().all(|d| matches!(*d, "scene" | "script")) {
            return Ok("Đã chạy".into());
        }
        // Đọc lại: nhận lệnh chưa có nghĩa là thiết bị đã làm.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let now = self.refresh().await?;
        let after: Vec<&Device> = order.devices.iter().filter_map(|d| now.iter().find(|n| n.id == d.id)).collect();
        if let Some(lost) = after.iter().find(|d| d.state == "unavailable") {
            return Err(format!("{} đang mất kết nối", lost.name));
        }
        let told: Vec<String> = after.iter().take(6).map(|d| format!("{}: {}", d.name, d.status())).collect();
        Ok(if after.len() > 6 { format!("Đã gửi lệnh tới {} thiết bị", after.len()) } else { told.join("; ") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nha() -> Vec<Device> {
        [
            ("light.tran", "Đèn trần", "Phòng khách", ""), ("light.ban", "Đèn bàn", "Phòng khách", ""), ("light.ngu", "Đèn ngủ", "Phòng ngủ", ""),
            ("light.bep", "Đèn bếp", "Bếp", ""), ("switch.san", "Đèn sân", "", ""), ("switch.nong", "Bình nóng lạnh", "Nhà tắm", ""),
            ("fan.tran", "Quạt trần", "Phòng khách", ""), ("climate.ngu", "Điều hoà", "Phòng ngủ", ""), ("cover.rem", "Rèm", "Phòng khách", "curtain"),
            ("cover.gara", "Cửa gara", "", "garage"), ("lock.chinh", "Cửa chính", "", ""), ("media_player.tv", "Tivi", "Phòng khách", ""),
            ("vacuum.r", "Robot", "", ""), ("scene.phim", "Xem phim", "", ""),
        ].map(|(id, name, area, class)| Device { id: id.into(), name: name.into(), area: area.into(), class: class.into(), state: "off".into(), ..Default::default() }).to_vec()
    }
    fn hear(said: &str) -> Option<(String, Vec<String>, Option<i64>)> {
        let q = quick(said, &nha())?;
        let (action, value) = (q.args["action"].as_str().unwrap().to_string(), q.args["value"].as_i64());
        let Found::These(d) = find(q.args["device"].as_str().unwrap(), &action, value, &nha()) else { panic!("{said}") };
        Some((action, d.into_iter().map(|d| d.id).collect(), value))
    }

    #[test]
    fn understands_the_house() {
        for (said, action, ids, value) in [
            ("Bật đèn phòng khách.", "on", vec!["light.tran", "light.ban"], None),
            ("Tắt đèn bàn đi", "off", vec!["light.ban"], None),
            ("Tắt hết đèn nhé", "off", vec!["light.tran", "light.ban", "light.ngu", "light.bep", "switch.san"], None),
            ("Lee ơi bật quạt giúp tôi", "on", vec!["fan.tran"], None),
            ("Bật điều hoà hai mươi sáu độ", "temperature", vec!["climate.ngu"], Some(26)),
            ("Cho máy lạnh phòng ngủ xuống 25 độ", "temperature", vec!["climate.ngu"], Some(25)),
            ("Chỉnh đèn ngủ ba mươi phần trăm", "brightness", vec!["light.ngu"], Some(30)),
            ("Kéo rèm lên", "open", vec!["cover.rem"], None), ("Đóng rèm phòng khách", "off", vec!["cover.rem"], None),
            ("Mở khoá cửa chính", "unlock", vec!["lock.chinh"], None), ("Mở cửa gara", "on", vec!["cover.gara"], None),
            ("Mở tivi lên", "on", vec!["media_player.tv"], None), ("Bật đèn sân", "on", vec!["switch.san"], None),
        ] {
            let want = Some((action.to_string(), ids.iter().map(|s| s.to_string()).collect(), value));
            assert_eq!(hear(said), want, "{said}");
        }
    }

    #[test]
    fn does_not_guess() {
        for said in ["Bật đèn", "Mở Zalo", "Bật nhạc Trịnh", "Tắt tiếng", "Bật đèn phòng tắm", "Đèn phòng khách đang bật không", "Bật điều hoà 99 độ",
                     "Bật đèn phòng khách rồi mở nhạc", "Giảm âm lượng còn 30", "Mở cửa", "Dừng lại", "Cửa chính"] {
            assert_eq!(hear(said), None, "{said}");
        }
        assert!(quick("Bật đèn bàn", &[]).is_none());
    }

    #[test]
    fn asks_before_risky_ones() {
        let order = |device: &str, action: &str| {
            let Found::These(devices) = find(device, action, None, &nha()) else { panic!("{device}") };
            Order { devices, action: action.into(), value: None }
        };
        for (d, a) in [("cửa chính", "unlock"), ("cửa gara", "open"), ("bình nóng lạnh", "on")] { assert!(order(d, a).ask(), "{d}"); }
        for (d, a) in [("cửa chính", "lock"), ("cửa gara", "close"), ("bình nóng lạnh", "off"), ("rèm", "open"), ("đèn bếp", "on"), ("xem phim", "run")] { assert!(!order(d, a).ask(), "{d}"); }
        assert_eq!(order("cửa gara", "on").label(), "Mở Cửa gara");
        assert_eq!(order("đèn phòng khách", "on").label(), "Bật Đèn trần (Phòng khách), Đèn bàn (Phòng khách)");
    }
}
