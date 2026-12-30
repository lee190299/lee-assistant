//! Tìm đúng ứng dụng từ cách gọi tự nhiên bằng tiếng Việt.
use std::path::PathBuf;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub path: PathBuf,
}

/// Cách gọi (đã bỏ dấu) -> tên ứng dụng, xếp theo thứ tự ưu tiên.
const ALIASES: &[(&[&str], &[&str])] = &[
    (&["trinh duyet", "trinh duyet web", "browser"], &["Google Chrome", "Chrome", "Safari", "Firefox", "Microsoft Edge", "Edge"]),
    (&["chrome"], &["Google Chrome", "Chrome"]),
    (&["ghi chu", "so ghi chu"], &["Notes", "Notepad"]),
    (&["lich"], &["Calendar"]),
    (&["thu", "hop thu", "email"], &["Mail", "Outlook"]),
    (&["nhac", "nghe nhac"], &["Music", "Spotify"]),
    (&["anh", "hinh anh", "thu vien anh"], &["Photos"]),
    (&["cai dat", "cai dat he thong"], &["System Settings", "Settings"]),
    (&["tin nhan"], &["Messages"]),
    (&["ban do"], &["Maps"]),
    (&["may tinh", "may tinh bo tui"], &["Calculator"]),
    (&["nhac nho", "loi nhac"], &["Reminders"]),
    (&["danh ba"], &["Contacts"]),
    (&["dong ho"], &["Clock"]),
    (&["thoi tiet"], &["Weather"]),
    (&["xem truoc"], &["Preview"]),
    (&["cua so lenh", "dong lenh"], &["Terminal", "Windows Terminal", "PowerShell"]),
    (&["tep", "quan ly tep", "thu muc"], &["Finder", "File Explorer", "Explorer"]),
    (&["cua hang ung dung"], &["App Store", "Microsoft Store"]),
    (&["vs code", "vscode"], &["Visual Studio Code"]),
    (&["word"], &["Microsoft Word"]),
    (&["excel"], &["Microsoft Excel"]),
    (&["powerpoint"], &["Microsoft PowerPoint"]),
];

pub fn normalize(text: &str) -> String {
    let plain: String = text
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .map(|c| match c {
            'đ' | 'Đ' => 'd',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect::<String>()
        .to_lowercase();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, PartialEq, Eq)]
pub enum Match {
    Found(App),
    Ambiguous(Vec<String>),
    Missing,
}

pub fn find_app(query: &str, apps: &[App]) -> Match {
    let full = normalize(query);
    let q = ["ung dung ", "phan mem ", "app "]
        .iter()
        .find_map(|p| full.strip_prefix(p))
        .unwrap_or(&full);
    if q.is_empty() {
        return Match::Missing;
    }
    if let Some(app) = apps.iter().find(|a| normalize(&a.name) == q) {
        return Match::Found(app.clone());
    }
    if let Some((_, names)) = ALIASES.iter().find(|(keys, _)| keys.contains(&q)) {
        if let Some(app) = names.iter().find_map(|n| apps.iter().find(|a| a.name.eq_ignore_ascii_case(n))) {
            return Match::Found(app.clone());
        }
    }
    let words: Vec<&str> = q.split(' ').collect();
    let by_words = apps.iter().filter(|a| {
        let name = normalize(&a.name);
        let parts: Vec<&str> = name.split(' ').collect();
        words.iter().all(|w| parts.contains(w))
    });
    let mut hits: Vec<App> = by_words.cloned().collect();
    if hits.is_empty() {
        // Nghe nhầm nhẹ: "teleg ram", "figmaa"...
        let joined = q.replace(' ', "");
        hits = apps
            .iter()
            .filter(|a| strsim::jaro_winkler(&normalize(&a.name).replace(' ', ""), &joined) >= 0.91)
            .cloned()
            .collect();
    }
    match hits.len() {
        0 => Match::Missing,
        1 => Match::Found(hits.remove(0)),
        _ => Match::Ambiguous(hits.into_iter().take(6).map(|a| a.name).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> Vec<App> {
        ["Google Chrome", "Safari", "Notes", "Calculator", "Zalo", "Telegram", "Microsoft Word",
         "Microsoft Excel", "Visual Studio Code", "Reminders", "Music", "Calendar"]
            .iter()
            .map(|n| App { name: n.to_string(), path: format!("/Applications/{n}.app").into() })
            .collect()
    }
    fn found(q: &str) -> String {
        match find_app(q, &apps()) {
            Match::Found(a) => a.name,
            other => panic!("{q}: {other:?}"),
        }
    }

    #[test]
    fn vietnamese_names() {
        assert_eq!(normalize("Đồng hồ  Báo-Thức"), "dong ho bao thuc");
        assert_eq!(found("trình duyệt"), "Google Chrome");
        assert_eq!(found("Ghi chú"), "Notes");
        assert_eq!(found("máy tính"), "Calculator");
        assert_eq!(found("nhạc"), "Music");
        assert_eq!(found("nhắc nhở"), "Reminders");
        assert_eq!(found("ứng dụng Zalo"), "Zalo");
        assert_eq!(found("teleg ram"), "Telegram");
        assert_eq!(found("vs code"), "Visual Studio Code");
    }

    #[test]
    fn unsure_is_never_a_guess() {
        assert!(matches!(find_app("microsoft", &apps()), Match::Ambiguous(v) if v.len() == 2));
        assert_eq!(find_app("photoshop", &apps()), Match::Missing);
        assert_eq!(find_app("  ", &apps()), Match::Missing);
    }
}
