//! Việc nào phải hỏi trước. Xét nút thật trên màn hình, không xét lời AI kể.
use crate::{apps::normalize, screen::{UiNode, WindowInfo}};

/// Khớp khi xuất hiện thành từ trọn vẹn trong nhãn. Giữ dấu: "mua" khác "mưa".
const RISKY: &[&str] = &[
    "gửi", "gởi", "xóa", "xoá", "gỡ", "mua", "thanh toán", "đặt hàng", "đặt mua", "đặt vé", "đặt phòng",
    "chuyển tiền", "chuyển khoản", "rút tiền", "nạp tiền", "đăng bài", "đăng tin", "đăng xuất", "xuất bản",
    "xác nhận", "đồng ý", "chấp nhận", "hủy", "huỷ", "không lưu", "bỏ thay đổi", "khôi phục cài đặt", "gọi",
    "chặn", "cho phép", "cài đặt ngay", "tắt máy", "khởi động lại",
    "send", "delete", "remove", "erase", "trash", "pay", "buy", "purchase", "order", "checkout", "submit",
    "publish", "transfer", "confirm", "uninstall", "install", "discard", "don't save", "don’t save", "sign out",
    "log out", "unsubscribe", "accept", "agree", "allow", "call", "block", "reset", "format", "shut down", "restart",
];
/// Chỉ khớp khi là toàn bộ nhãn, vì quá phổ biến trong câu dài.
const RISKY_ALONE: &[&str] = &["đăng", "bình luận", "chia sẻ", "trả lời", "post", "share", "reply", "comment", "tweet"];

/// Nơi dán nhiều dòng hoặc nhấn Enter có thể chạy lệnh.
const TERMINALS: &[&str] = &["terminal", "iterm", "warp", "ghostty", "kitty", "alacritty", "powershell", "cmd", "windowsterminal", "code", "cursor"];
const SEARCH_BOXES: &[&str] = &["tim", "search", "address", "dia chi", "url", "omnibox", "loc", "filter", "find"];
/// Không đọc màn hình của các app giữ mật khẩu.
const PRIVATE_APPS: &[&str] = &["1password", "bitwarden", "keychain access", "passwords", "mat khau", "keepass", "keepassxc", "lastpass", "dashlane"];

/// Phím tắt vô hại; mọi tổ hợp khác đều hỏi.
const SAFE_KEYS: &[&str] = &[
    "up", "down", "left", "right", "home", "end", "pageup", "pagedown", "tab", "shift+tab", "escape", "esc",
    "mod+a", "mod+c", "mod+v", "mod+z", "mod+shift+z", "mod+f", "mod+g", "mod+t", "mod+n", "mod+l", "mod+r",
    "mod+s", "mod+o", "mod+p", "mod+b", "mod+i", "mod+u", "mod+k", "mod+=", "mod+-", "mod+0", "mod+1", "mod+2",
    "mod+3", "mod+4", "mod+5", "mod+6", "mod+7", "mod+8", "mod+9", "mod+[", "mod+]", "mod+left", "mod+right",
    "mod+up", "mod+down", "mod+shift+t", "ctrl+tab", "ctrl+shift+tab", "alt+left", "alt+right",
    "mod+h", "mod+m", "mod+x", "mod+y", "mod+d", "mod+shift+[", "mod+shift+]", "mod+`", "ctrl+mod+f", "mod+shift+f",
    "f3", "f5", "f11", "shift+n", "shift+p", "shift+,", "shift+.", "shift+space",
    "play_pause", "media_next", "media_prev", "volume_up", "volume_down", "mute",
];

fn has_word(app: &WindowInfo, list: &[&str]) -> bool {
    let name = format!(" {} ", normalize(app.process_name.trim_end_matches(".exe")));
    list.iter().any(|w| name.contains(&format!(" {w} ")))
}

pub fn is_private(app: &WindowInfo) -> bool {
    has_word(app, PRIVATE_APPS)
}

pub fn risky_label(role: &str, label: &str) -> bool {
    let words: String = label.to_lowercase().chars()
        .map(|c| if c.is_alphanumeric() || "'’".contains(c) { c } else { ' ' }).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if RISKY_ALONE.contains(&words.as_str()) {
        return true;
    }
    // Dòng và liên kết dài thường là tiêu đề bài viết, không phải nút.
    if matches!(role, "item" | "link" | "text" | "group") && words.chars().count() > 30 {
        return false;
    }
    let padded = format!(" {words} ");
    RISKY.iter().any(|w| padded.contains(&format!(" {w} ")))
}

/// Lý do cần hỏi khi bấm nút, hoặc `None` nếu bấm được ngay.
pub fn click(node: &UiNode) -> Option<String> {
    if matches!(node.role.as_str(), "edit" | "combo") {
        return None; // ô "Gửi tin nhắn" chỉ nhận con trỏ
    }
    let help = node.help.as_deref().unwrap_or("");
    if let Some(l) = [node.name.as_str(), help].into_iter().find(|l| risky_label(&node.role, l)) {
        return Some(format!("“{}”", l.trim()));
    }
    let readable = |s: &str| s.chars().any(|c| !c.is_whitespace() && !('\u{e000}'..='\u{f8ff}').contains(&c));
    let anonymous = !readable(&node.name) && !readable(help);
    let button = matches!(node.role.as_str(), "btn" | "link" | "menu" | "img" | "group" | "custom");
    (anonymous && button).then(|| "một nút không có tên".to_string())
}

/// Enter có thể gửi tin, chạy lệnh hoặc bấm nút đang chọn. Chỉ ô tìm kiếm là chắc chắn an toàn.
pub fn enter(app: &WindowInfo, focused: Option<&UiNode>) -> bool {
    let Some(node) = focused else { return true };
    if !matches!(node.role.as_str(), "edit" | "combo") {
        return click(node).is_some() || !matches!(node.role.as_str(), "item" | "link" | "menu" | "tab");
    }
    let label = normalize(&format!("{} {}", node.name, node.automation_id));
    let padded = format!(" {label} ");
    let search = SEARCH_BOXES.iter().any(|w| padded.contains(&format!(" {w} ")));
    !search || has_word(app, TERMINALS)
}

/// Dán nhiều dòng vào Terminal có thể chạy lệnh ngay.
pub fn paste(app: &WindowInfo, text: &str) -> bool {
    text.contains(['\n', '\r']) && has_word(app, TERMINALS)
}

/// Chuẩn hoá tên phím; "mod" là Cmd trên Mac và Ctrl ở nơi khác.
pub fn canonical_keys(combo: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let mut parts: Vec<String> = combo.to_lowercase().replace("++", "+=").split('+').map(|p| match p.trim() {
        "cmd" | "command" | "meta" | "super" | "win" => if mac { "mod" } else { "win" }.into(),
        "ctrl" | "control" => if mac { "ctrl" } else { "mod" }.into(),
        "option" | "opt" => "alt".into(),
        "return" => "enter".into(),
        "arrowup" => "up".into(), "arrowdown" => "down".into(),
        "arrowleft" => "left".into(), "arrowright" => "right".into(),
        other => other.to_string(),
    }).filter(|p| !p.is_empty()).collect();
    let main = parts.pop().unwrap_or_default();
    let rank = |p: &String| ["ctrl", "mod", "win", "alt", "shift"].iter().position(|m| m == p).unwrap_or(9);
    parts.sort_by_key(rank);
    parts.dedup();
    parts.push(main);
    parts.join("+")
}

pub fn real_keys(canonical: &str) -> String {
    canonical.replace("mod", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" })
}

const BROWSERS: &[&str] = &["chrome", "safari", "firefox", "edge", "msedge", "brave", "arc", "opera", "coc coc", "cococ", "browser"];

pub fn is_browser(app: &WindowInfo) -> bool {
    has_word(app, BROWSERS)
}

/// Phím tắt vô hại thì làm luôn. Chỉ hỏi khi có thể gửi, xoá, đóng mất việc, hoặc không rõ hậu quả.
pub fn keys(app: &WindowInfo, canonical: &str, focused: Option<&UiNode>) -> bool {
    let fixed = if cfg!(target_os = "macos") { canonical.to_string() } else {
        canonical.replace("mod+tab", "ctrl+tab").replace("mod+shift+tab", "ctrl+shift+tab")
    };
    if SAFE_KEYS.contains(&fixed.as_str()) {
        return false;
    }
    match fixed.as_str() {
        "enter" => enter(app, focused),
        // Một phím đơn: phóng to, tạm dừng, tua, tắt tiếng video. Trong Terminal thì có thể là lệnh.
        k if k.chars().count() == 1 => has_word(app, TERMINALS),
        // Phím cách còn bấm nút đang được chọn.
        "space" => has_word(app, TERMINALS) || focused.is_some_and(|n| n.role != "edit" && !n.name.is_empty() && click(n).is_some()),
        // Xoá chữ trong ô nhập thì được; ngoài ô nhập có thể xoá tệp hoặc email.
        "backspace" => !focused.is_some_and(|n| n.role == "edit"),
        // Đóng tab trình duyệt mở lại được.
        "mod+w" => !has_word(app, BROWSERS),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(role: &str, name: &str) -> UiNode {
        UiNode { role: role.into(), name: name.into(), is_enabled: true, ..Default::default() }
    }
    fn app(name: &str) -> WindowInfo {
        WindowInfo { process_name: name.into(), ..Default::default() }
    }

    #[test]
    fn asks_before_consequences() {
        for l in ["Gửi", "Xoá tin nhắn", "Xóa", "Thanh toán ngay", "Mua ngay", "Đăng", "ĐỒNG Ý", "Send", "Don’t Save", "", "\u{e8bb}"] {
            assert!(click(&node("btn", l)).is_some(), "{l}");
        }
        for l in ["Dự báo mưa", "Đăng nhập", "Cài đặt", "Tìm kiếm", "Trang chủ", "Sender details", "Mở"] {
            assert!(click(&node("btn", l)).is_none(), "{l}");
        }
        assert!(click(&node("edit", "Gửi tin nhắn")).is_none());
        assert!(click(&node("link", "Kinh nghiệm mua nhà lần đầu cho vợ chồng trẻ")).is_none());
    }

    #[test]
    fn enter_is_free_only_in_search_boxes() {
        assert!(!enter(&app("Google Chrome"), Some(&node("edit", "Address and search bar"))));
        assert!(!enter(&app("Zalo"), Some(&node("edit", "Tìm kiếm"))));
        assert!(enter(&app("Zalo"), Some(&node("edit", "Nhập @, tin nhắn tới Mẹ"))));
        assert!(enter(&app("Google Chrome"), Some(&node("edit", "Aa"))));
        assert!(enter(&app("Terminal"), Some(&node("edit", "search"))));
        assert!(enter(&app("Zalo"), None));
        assert!(enter(&app("Finder"), Some(&node("btn", "OK"))));
        assert!(paste(&app("Terminal"), "ls\n") && !paste(&app("Notes"), "a\nb"));
        assert!(is_private(&app("1Password")) && !is_private(&app("Notes")));
    }

    #[test]
    fn only_consequential_keys_ask() {
        let m = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
        let chrome = app("Google Chrome");
        let ask = |a: &WindowInfo, k: &str, f: Option<&UiNode>| keys(a, &canonical_keys(k), f);
        for ok in ["f", "k", "m", "space", "0", "Ctrl+Tab", "escape", "f11", &format!("Shift+{m}+T"), &format!("{m}+c"), &format!("{m}+w")] {
            assert!(!ask(&chrome, ok, None), "{ok}");
        }
        for bad in [format!("{m}+q"), format!("{m}+backspace"), format!("{m}+enter"), "delete".into(), "alt+f4".into(), "backspace".into(), "enter".into()] {
            assert!(ask(&chrome, &bad, None), "{bad}");
        }
        assert!(ask(&chrome, "space", Some(&node("btn", "Gửi"))) && !ask(&chrome, "space", Some(&node("btn", "Phát"))));
        assert!(!ask(&chrome, "backspace", Some(&node("edit", "Aa"))));
        assert!(ask(&app("Terminal"), "y", None) && ask(&app("Notes"), &format!("{m}+w"), None));
        assert_eq!(real_keys(&canonical_keys(&format!("{m}+c"))), format!("{m}+c"));
    }
}
