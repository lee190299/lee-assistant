//! Lệnh ngắn tiếng Việt làm được ngay, không cần hỏi AI.
//! Chỉ nhận khi CẢ câu là một lệnh; còn thừa chữ nào không hiểu thì nhường cho AI.
use crate::apps::{find_app, normalize, App, Match};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct Quick {
    pub tool: &'static str,
    pub args: Value,
    /// Chỉ có nghĩa trong trình duyệt, khi con trỏ không nằm trong ô nhập chữ.
    pub in_page: bool,
}

const SITES: &[(&[&str], &str)] = &[
    (&["youtube", "you tube", "du tup", "iu tup", "diu tup", "giu tup", "yu tup"], "https://www.youtube.com"),
    (&["facebook", "face book", "phay buc", "phe buc", "phay but"], "https://www.facebook.com"),
    (&["gmail", "g mail", "gi meo", "gi mail"], "https://mail.google.com"),
    (&["google", "gu go", "gu gan", "gu gol"], "https://www.google.com"),
    (&["tiktok", "tik tok", "tich toc", "tic toc"], "https://www.tiktok.com"),
    (&["vnexpress", "vn express", "bao vnexpress"], "https://vnexpress.net"),
    (&["google drive"], "https://drive.google.com"),
    (&["chat gpt", "chatgpt"], "https://chatgpt.com"),
    (&["shopee", "sop pi", "sop pe"], "https://shopee.vn"),
];
/// Cách model nghe có thể chép tên nước ngoài.
const SOUNDS_LIKE: &[(&str, &str)] = &[
    ("gia lo", "zalo"), ("da lo", "zalo"), ("za lo", "zalo"), ("ja lo", "zalo"), ("gia no", "zalo"),
    ("crom", "chrome"), ("co rom", "chrome"), ("google crom", "chrome"), ("gu go crom", "chrome"),
    ("tele gam", "telegram"), ("te le gam", "telegram"), ("te le gram", "telegram"),
    ("sa pha ri", "safari"), ("sa fa ri", "safari"), ("phai do", "finder"),
];
/// Cụm từ nên nghe cho đúng, kèm tên ứng dụng trên máy.
pub const HOT_PHRASES: &[&str] = &[
    "Zalo", "YouTube", "Facebook", "Google Chrome", "Chrome", "Safari", "Telegram", "Gmail", "TikTok", "Google",
    "cuộn xuống", "cuộn lên", "cuộn từ từ", "âm lượng", "tắt tiếng", "bật tiếng", "phóng to", "thu nhỏ",
    "toàn màn hình", "tạm dừng", "phát tiếp", "dừng lại", "đóng tab", "tab mới", "ghi chú", "tải lại trang",
];

/// Chỉ khi cả câu là lệnh dừng; "dừng nhạc lại" là một việc cần làm.
pub fn is_stop(heard: &str) -> bool {
    matches!(normalize(heard).as_str(),
        "dung" | "dung lai" | "dung lai di" | "dung ngay" | "thoi" | "thoi dung" | "thoi dung lai" | "ngung" | "ngung lai"
        | "huy" | "huy di" | "khoan" | "khoan da" | "stop"
        | "dung choi" | "dung choi di" | "ngung choi" | "thoi khong choi nua" | "khong choi nua" | "dung cuon" | "dung cuon lai")
}

/// Tiếng ậm ừ, không đáng gọi AI khi không có cuộc trò chuyện nào đang mở.
pub fn is_filler(heard: &str) -> bool {
    matches!(normalize(heard).as_str(), "" | "u" | "a" | "o" | "um" | "uh" | "ok" | "oke" | "vang" | "da" | "roi" | "u roi" | "khong" | "co" | "phai" | "ha" | "nay")
}

pub(crate) fn trim(full: &str) -> String {
    let mut s = format!("{full} ");
    let starts = ["lee oi ", "li oi ", "oi ", "nay ", "ban ", "hay ", "em ", "lam on ", "giup toi ", "giup minh ", "giup ", "cho toi ", "cho minh ", "ok "];
    while let Some(rest) = starts.iter().find_map(|p| s.strip_prefix(p)) {
        s = rest.to_string();
    }
    let ends = [" di", " nhe", " nha", " a", " voi", " giup toi", " giup minh", " giup", " cho toi", " cho minh", " dum", " ho", " nao", " lee"];
    let mut s = s.trim().to_string();
    while let Some(rest) = ends.iter().find_map(|e| s.strip_suffix(e)) {
        s = rest.to_string();
    }
    s
}

/// 0..=100, viết bằng số hoặc bằng chữ.
pub(crate) fn number(text: &str) -> Option<i64> {
    let text = text.trim_end_matches(" phan tram").trim();
    if let Ok(n) = text.parse::<i64>() {
        return (0..=100).contains(&n).then_some(n);
    }
    let digit = |w: &str| Some(match w {
        "khong" => 0, "mot" => 1, "hai" => 2, "ba" => 3, "bon" | "tu" => 4, "nam" | "lam" | "nham" => 5,
        "sau" => 6, "bay" => 7, "tam" => 8, "chin" => 9, _ => return None,
    });
    match text.split(' ').collect::<Vec<_>>().as_slice() {
        ["mot", "tram"] | ["toi", "da"] | ["het", "co"] => Some(100),
        ["muoi"] => Some(10),
        ["muoi", b] => digit(b).map(|b| 10 + b),
        [a, "muoi"] => digit(a).filter(|a| *a > 1).map(|a| a * 10),
        [a, "muoi", b] => Some(digit(a).filter(|a| *a > 1)? * 10 + digit(b)?),
        [a] => digit(a),
        _ => None,
    }
}

pub fn quick(heard: &str, apps: &[App]) -> Option<Quick> {
    let s = trim(&normalize(heard));
    let go = |tool, args| Some(Quick { tool, args, in_page: false });
    let key = |keys: &str| Some(Quick { tool: "press_keys", args: json!({"keys": keys}), in_page: true });
    let cmd = |k: &str| key(&format!("{}+{k}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" }));
    let scroll = |direction: &str, amount: &str| go("scroll", json!({"direction": direction, "amount": amount}));

    match s.as_str() {
        "cuon xuong" | "keo xuong" | "luot xuong" | "xuong duoi" | "cuon trang xuong" | "cuon tiep" => return scroll("down", "half"),
        "cuon len" | "keo len" | "luot len" | "len tren" | "cuon trang len" => return scroll("up", "half"),
        "cuon xuong chut" | "cuon xuong mot chut" | "cuon xuong chut nua" | "cuon xuong mot chut nua" | "xuong chut nua" | "xuong mot chut" => return scroll("down", "little"),
        "cuon len chut" | "cuon len mot chut" | "cuon len chut nua" | "cuon len mot chut nua" | "len chut nua" | "len mot chut" => return scroll("up", "little"),
        "cuon xuong nua" | "xuong nua" | "sang trang" | "cuon xuong mot trang" => return scroll("down", "page"),
        "cuon len nua" | "len nua" | "cuon len mot trang" => return scroll("up", "page"),
        "len dau trang" | "ve dau trang" | "cuon len dau trang" | "len dau" => return scroll("up", "edge"),
        "xuong cuoi trang" | "cuon xuong cuoi trang" | "ve cuoi trang" | "xuong cuoi" => return scroll("down", "edge"),
        "cuon tu tu" | "cuon xuong tu tu" | "cuon cham" | "cuon xuong tu tu cho toi doc" | "cuon tu tu cho toi doc" | "tu cuon" =>
            return go("scroll", json!({"direction": "down", "seconds": 60})),
        "tat tieng" | "im lang" => return go("set_muted", json!({"muted": true})),
        "bat tieng" | "mo tieng" | "bat tieng len" | "bat tieng lai" => return go("set_muted", json!({"muted": false})),
        "to len" | "to tieng len" | "tang am luong" | "cho to len" | "lon tieng len" | "van to len" | "to them" | "to len mot chut" | "to len chut nua" | "to hon" => return go("set_volume", json!({"change": 15})),
        "nho bot" | "nho tieng lai" | "nho tieng" | "giam am luong" | "cho nho bot" | "van nho lai" | "be bot" | "nho tieng bot" | "nho bot mot chut" | "nho bot chut nua" | "nho hon" => return go("set_volume", json!({"change": -15})),
        "phong to" | "toan man hinh" | "phong to toan man hinh" | "xem toan man hinh" | "phong to video" => return key("f"),
        "thu nho" | "thu nho lai" | "thoat toan man hinh" | "thu nho video" => return key("escape"),
        "tam dung" | "tam dung video" | "dung video" | "dung nhac" | "phat tiep" | "phat video" | "choi tiep video" => return go("press_keys", json!({"keys": "play_pause"})),
        "bai tiep theo" | "chuyen bai" | "bai khac" => return go("press_keys", json!({"keys": "media_next"})),
        "tab moi" | "mo tab moi" | "mo tab" => return cmd("t"),
        "dong tab" | "dong tab nay" | "tat tab" | "tat tab nay" => return cmd("w"),
        "mo lai tab" | "mo lai tab vua dong" => return cmd("shift+t"),
        "tab tiep theo" | "tab sau" | "chuyen tab" | "tab ke tiep" => return key("ctrl+tab"),
        "tab truoc" | "tab truoc do" => return key("ctrl+shift+tab"),
        "tai lai" | "tai lai trang" => return cmd("r"),
        "quay lai" | "quay lai trang truoc" | "ve trang truoc" | "tro lai" => return if cfg!(target_os = "macos") { cmd("[") } else { key("alt+left") },
        _ => {}
    }
    for lead in ["am luong ", "dat am luong ", "chinh am luong ", "de am luong ", "cho am luong "] {
        if let Some(rest) = s.strip_prefix(lead) {
            let rest = ["xuong ", "len ", "con ", "ve ", "o muc ", "la "].iter().fold(rest, |r, p| r.strip_prefix(p).unwrap_or(r));
            return number(rest).and_then(|n| go("set_volume", json!({"level": n})));
        }
    }
    for lead in ["giam am luong ", "tang am luong "] {
        // "giảm âm lượng còn 30" rõ ràng; "giảm âm lượng 30" thì không, để AI hỏi.
        if let Some(rest) = s.strip_prefix(lead) {
            let rest = ["con ", "xuong con ", "xuong ", "len ", "ve "].iter().find_map(|p| rest.strip_prefix(p))?;
            return number(rest).and_then(|n| go("set_volume", json!({"level": n})));
        }
    }
    let app = |rest: &str| -> Option<String> {
        let rest = ["ung dung ", "app ", "phan mem "].iter().find_map(|p| rest.strip_prefix(p)).unwrap_or(rest);
        let name = SOUNDS_LIKE.iter().find(|(h, _)| *h == rest).map_or(rest, |(_, n)| n);
        if name.split(' ').count() > 4 { return None; }
        match find_app(name, apps) { Match::Found(a) => Some(a.name), _ => None }
    };
    for lead in ["mo ", "bat ", "khoi dong ", "vao ", "chuyen sang ", "chay "] {
        if let Some(rest) = s.strip_prefix(lead) {
            let rest = rest.strip_suffix(" len").unwrap_or(rest);
            if let Some(name) = app(rest) {
                return go("open_app", json!({"name": name}));
            }
            let site = rest.strip_prefix("trang web ").or_else(|| rest.strip_prefix("trang ")).unwrap_or(rest);
            return SITES.iter().find(|(names, _)| names.contains(&site)).and_then(|(_, url)| go("open_url", json!({"url": url})));
        }
    }
    for lead in ["thoat ", "dong ", "tat "] {
        if let Some(rest) = s.strip_prefix(lead) {
            return app(rest).and_then(|name| go("quit_app", json!({"name": name})));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Option<(&'static str, Value)> {
        let apps: Vec<App> = ["Google Chrome", "Safari", "Notes", "Zalo", "Telegram", "Music", "System Settings", "Calendar", "Calculator"]
            .iter().map(|n| App { name: n.to_string(), path: n.into() }).collect();
        quick(text, &apps).map(|q| (q.tool, q.args))
    }

    #[test]
    fn understands_everyday_commands() {
        for (said, tool, args) in [
            ("Cuộn xuống.", "scroll", json!({"direction": "down", "amount": "half"})),
            ("Cuộn xuống chút nữa đi.", "scroll", json!({"direction": "down", "amount": "little"})),
            ("Lee ơi, cuộn từ từ cho tôi đọc nhé", "scroll", json!({"direction": "down", "seconds": 60})),
            ("Mở Zalo.", "open_app", json!({"name": "Zalo"})),
            ("Mở gia lô cho tôi", "open_app", json!({"name": "Zalo"})),
            ("Bật ghi chú lên", "open_app", json!({"name": "Notes"})),
            ("Mở trình duyệt", "open_app", json!({"name": "Google Chrome"})),
            ("Vào YouTube", "open_url", json!({"url": "https://www.youtube.com"})),
            ("Giảm âm lượng còn ba mươi phần trăm.", "set_volume", json!({"level": 30})),
            ("Âm lượng 45", "set_volume", json!({"level": 45})),
            ("Cho nhỏ bớt", "set_volume", json!({"change": -15})),
            ("Tắt tiếng", "set_muted", json!({"muted": true})),
            ("Tắt Zalo đi", "quit_app", json!({"name": "Zalo"})),
            ("Phóng to toàn màn hình", "press_keys", json!({"keys": "f"})),
            ("Thu nhỏ lại", "press_keys", json!({"keys": "escape"})),
            ("Tạm dừng", "press_keys", json!({"keys": "play_pause"})),
        ] {
            assert_eq!(run(said), Some((tool, args)), "{said}");
        }
        for (words, n) in [("hai mươi lăm", 25), ("mười", 10), ("mười lăm", 15), ("một trăm", 100), ("bảy mươi mốt", 71), ("80 phần trăm", 80)] {
            assert_eq!(number(&normalize(words)), Some(n), "{words}");
        }
    }

    #[test]
    fn leaves_the_rest_to_the_model() {
        for said in ["Mở Zalo rồi nhắn cho mẹ", "Mở nhạc Trịnh", "Bật đèn phòng khách", "Mở ghi chú rồi viết mai mua sữa",
                     "Tắt thông báo", "Giảm âm lượng 30", "Âm lượng đang bao nhiêu", "Tìm nhạc trên YouTube", "Xoá tin nhắn", "Mở Photoshop"] {
            assert_eq!(run(said), None, "{said}");
        }
        assert!(is_stop("Dừng lại!") && !is_stop("Dừng nhạc lại"));
        assert!(is_filler("Ừ.") && !is_filler("Mấy giờ rồi"));
    }
}
