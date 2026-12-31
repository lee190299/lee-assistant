//! Đọc câu trả lời thành tiếng ngay trên máy, cho các model chỉ trả về chữ.

/// PCM 16-bit, 24 kHz, mono. `None` khi máy không có giọng tiếng Việt; lúc đó chỉ hiện chữ.
#[cfg(target_os = "macos")]
pub async fn speak(text: &str) -> Option<Vec<u8>> {
    use std::process::Stdio;
    use tokio::{io::AsyncWriteExt, process::Command, sync::OnceCell};
    static VOICE: OnceCell<Option<String>> = OnceCell::const_new();
    let voice = VOICE.get_or_init(|| async {
        let list = Command::new("/usr/bin/say").args(["-v", "?"]).output().await.ok()?;
        pick(&String::from_utf8_lossy(&list.stdout))
    }).await.as_ref()?;

    let file = std::env::temp_dir().join(format!("lee-{}-{}.wav", std::process::id(), crate::session::next_id()));
    struct Remove<'a>(&'a std::path::Path);
    impl Drop for Remove<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0);
        }
    }
    let _remove = Remove(&file);
    // Lời đọc đi qua stdin nên không bao giờ bị hiểu thành tham số.
    let mut say = Command::new("/usr/bin/say")
        .args(["-v", voice, "--file-format=WAVE", "--data-format=LEI16@24000", "-o"]).arg(&file).args(["-f", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).spawn().ok()?;
    let mut input = say.stdin.take()?;
    input.write_all(text.as_bytes()).await.ok()?;
    drop(input);
    say.wait().await.ok()?.success().then_some(())?;
    samples(&std::fs::read(&file).ok()?)
}

#[cfg(not(target_os = "macos"))]
pub async fn speak(_: &str) -> Option<Vec<u8>> {
    None
}

/// Giọng tiếng Việt tốt nhất trong danh sách `say -v ?`, mỗi dòng "Tên   vi_VN    # câu mẫu".
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn pick(list: &str) -> Option<String> {
    let names: Vec<&str> = list.lines().filter_map(|l| Some(l.split_once(" vi_VN")?.0.trim())).collect();
    names.iter().find(|n| n.contains("Premium")).or_else(|| names.iter().find(|n| n.contains("Enhanced")))
        .or(names.first()).map(|n| n.to_string())
}

/// Phần tiếng trong tệp WAV.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn samples(wav: &[u8]) -> Option<Vec<u8>> {
    let mut at = 12;
    while let Some(head) = wav.get(at..at + 8) {
        let size = u32::from_le_bytes(head[4..8].try_into().ok()?) as usize;
        if &head[..4] == b"data" {
            let end = (at + 8).saturating_add(size).min(wav.len());
            return Some(wav[at + 8..end].to_vec()).filter(|d| !d.is_empty());
        }
        at = at.checked_add(8 + size + size % 2)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_vietnamese_voice_and_reads_wav() {
        let list = "Karen               en_AU    # Hello\nLinh                vi_VN    # Xin chào\nLinh (Enhanced)     vi_VN    # Xin chào\n";
        assert_eq!(pick(list).as_deref(), Some("Linh (Enhanced)"));
        assert_eq!(pick("Karen  en_AU # Hello"), None);
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x03\0\0\0abc\0data\x04\0\0\0".to_vec();
        wav.extend([1, 2, 3, 4]);
        assert_eq!(samples(&wav), Some(vec![1, 2, 3, 4]));
        assert_eq!(samples(b"RIFF"), None);
    }
}
