//! Nhận ra lời gọi "Hi Lee", "Lee ơi" trong chữ máy vừa nghe.
//! Model chỉ biết tiếng Việt nên hay chép "Hi Lee" thành "hai ly", "hay li"... Vì vậy có hai mức:
//! chắc chắn thì nhận ngay giữa câu; gần giống thì chỉ nhận khi người nói gọi xong rồi ngừng, hoặc nói tiếp một lệnh ngắn.
use crate::apps::normalize;

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// Phần nói sau lời gọi.
    pub rest: String,
    pub sure: bool,
}

const HELLO: &[&str] = &["hi", "hey", "hê", "hay", "hây", "hei", "hế"];
const LIKE_HELLO: &[&str] = &["hai", "hài", "hải", "hì", "hí", "he", "hề", "hệ"];
/// Không có "lý": đó là tên người và một từ thường gặp (lý do, lý giải).
const NAME: &[&str] = &["lee", "li", "ly", "lì", "lỳ"];
const JOINED: &[&str] = &["hilee", "hili", "hily", "heli", "hely", "haili", "haily", "hayli", "hayly", "heylee"];
/// "Hay ly hôn", "hi ly nước": không phải gọi.
const NOT_A_CALL: &[&str] = &["hôn", "dị", "khai", "kỳ", "nước", "cà", "trà", "bia", "rượu", "sữa", "sinh", "kem", "nữa", "này", "kia"];

/// `learned` là những cách máy từng chép lời gọi của chính người dùng, đã `normalize`.
/// `is_command` cho biết phần còn lại có phải một lệnh ngắn không.
pub fn called(text: &str, learned: &[String], is_command: impl Fn(&str) -> bool) -> Option<Call> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let bare: Vec<String> = words.iter().take(5)
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).collect();
    let word = |i: usize| bare.get(i).map_or("", String::as_str);
    let rest = |n: usize| words[n.min(words.len())..].join(" ");
    let has = |list: &[&str], w: &str| list.contains(&w);

    if has(NAME, word(0)) && word(1) == "ơi" {
        return Some(Call { rest: rest(2), sure: true });
    }
    if has(HELLO, word(0)) && has(NAME, word(1)) {
        return (!has(NOT_A_CALL, word(2))).then(|| Call { rest: rest(2), sure: true });
    }
    let close = if (has(LIKE_HELLO, word(0)) && has(NAME, word(1))) || (has(HELLO, word(0)) && word(1) == "lê") {
        Some(2)
    } else if has(JOINED, word(0)) {
        Some(1)
    } else {
        // Người dùng đã dạy: so cả cụm đầu câu.
        learned.iter().filter(|l| !l.is_empty()).find_map(|l| {
            let n = l.split(' ').count();
            (words.len() >= n && normalize(&words[..n].join(" ")) == *l).then_some(n)
        })
    }?;
    let rest = rest(close);
    (normalize(&rest).is_empty() || is_command(&rest)).then_some(Call { rest, sure: false })
}

/// Cụm người dùng muốn dạy có dùng được không.
pub fn lesson(text: &str) -> Option<String> {
    let plain = normalize(text);
    (2..=4).contains(&plain.split(' ').count()).then_some(plain)
}

/// Người dùng bảo Lee thôi nghe.
pub fn is_goodbye(text: &str) -> bool {
    matches!(normalize(text).as_str(), "di ngu di" | "ngu di" | "nghi di" | "tam biet" | "tam biet lee" | "cam on lee" | "xong roi cam on" | "the thoi" | "het roi" | "khong con gi nua")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hear(text: &str) -> Option<(String, bool)> {
        called(text, &["ha ly".into()], |r| normalize(r).starts_with("cuon")).map(|c| (c.rest, c.sure))
    }

    #[test]
    fn hears_its_name() {
        for (text, rest, sure) in [
            ("Hi Lee", "", true), ("Hi ly, mở Zalo.", "mở Zalo.", true), ("Hay lì mai trời có mưa không?", "mai trời có mưa không?", true),
            ("Lì ơi, cuộn xuống.", "cuộn xuống.", true), ("Lee ơi", "", true),
            ("Hai ly.", "", false), ("Heli.", "", false), ("Hai ly, cuộn xuống.", "cuộn xuống.", false),
            ("Hà ly.", "", false), // đã được dạy
        ] {
            assert_eq!(hear(text), Some((rest.to_string(), sure)), "{text}");
        }
    }

    #[test]
    fn ignores_ordinary_talk() {
        for text in ["Hai ly nước cam nhé.", "Cho tôi hai ly cà phê sữa đá.", "Chị lý ơi, ra đây tôi bảo.", "Lý ơi!", "Lý do là hai bên chưa ly hôn.",
                     "Hãy lý giải giúp tôi chuyện này.", "Hay ly hôn đi.", "Hai lít xăng giá bao nhiêu?", "Hai ly nữa là chạm vạch rồi.", "Hà ly nước cam", "", "Ừ"] {
            assert_eq!(hear(text), None, "{text}");
        }
        assert_eq!(lesson("Thay vì."), Some("thay vi".into()));
        assert!(lesson("Hà").is_none() && lesson("một câu nói dài hơn bốn chữ").is_none());
    }
}
