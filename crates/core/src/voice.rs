//! Đọc câu trả lời thành tiếng ngay trên máy, cho các model chỉ trả về chữ.
//! Dùng VieNeu-TTS; khi chưa tải xong model thì tạm dùng giọng tiếng Việt của macOS.
use async_trait::async_trait;
use rand::{rngs::StdRng, SeedableRng};
use serde::Serialize;
use std::{panic::{catch_unwind, AssertUnwindSafe}, path::{Path, PathBuf}, sync::{mpsc, Arc, Mutex}, time::Duration};
use tokio::sync::{mpsc::UnboundedSender, oneshot};
use vieneu_tts::{download_models_with_options, load_preset_voice_infos_from_file, DownloadOptions, ModelVariant, SynthParams, VieNeuEngine};

/// Một mẩu tiếng PCM 16-bit mono.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub pcm: Vec<u8>,
    pub rate: u32,
}

#[async_trait]
pub trait Voice: Send + Sync {
    /// Đọc `text`, gửi dần từng mẩu. Bên nhận đóng lại là thôi đọc.
    async fn speak(&self, text: &str, out: UnboundedSender<Sound>);
}

/// Tên lựa chọn "giọng của macOS" trong Cài đặt.
pub const SYSTEM: &str = "system";
const CATALOG: &str = include_str!("../../../vendor/vieneu/assets/voices_v3_turbo.json");
/// Lâu không đọc thì trả lại khoảng nửa GB RAM.
const KEEP_LOADED: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceInfo {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum VoiceState {
    Missing,
    Downloading,
    Ready,
    Failed { why: String },
}

enum Job {
    Warm,
    Speak { text: String, voice: String, out: UnboundedSender<Sound>, done: oneshot::Sender<bool> },
}

pub struct Vieneu {
    home: PathBuf,
    state: Mutex<VoiceState>,
    jobs: Mutex<Option<mpsc::Sender<Job>>>,
}

fn has_model(home: &Path) -> bool {
    vieneu_tts::is_variant_ready(home, &ModelVariant::TurboQ8Gguf, Default::default()) && vieneu_tts::resolve_sea_g2p_dict(home).is_some()
}

impl Vieneu {
    /// `home` là thư mục riêng của app, model nằm trong đó.
    pub fn new(home: PathBuf) -> Arc<Self> {
        let state = if has_model(&home) { VoiceState::Ready } else { VoiceState::Missing };
        Arc::new(Self { home, state: Mutex::new(state), jobs: Mutex::default() })
    }

    pub fn state(&self) -> VoiceState {
        self.state.lock().unwrap().clone()
    }

    fn catalog(&self) -> Result<PathBuf, String> {
        let path = self.home.join("assets/voices_v3_turbo.json");
        if std::fs::metadata(&path).map_or(true, |m| m.len() != CATALOG.len() as u64) {
            std::fs::create_dir_all(self.home.join("assets")).map_err(|e| e.to_string())?;
            std::fs::write(&path, CATALOG).map_err(|e| e.to_string())?;
        }
        Ok(path)
    }

    pub fn voices(&self) -> Result<Vec<VoiceInfo>, String> {
        let mut all = load_preset_voice_infos_from_file(&self.catalog()?)?;
        all.sort_by_key(|v| v.featured.unwrap_or(u32::MAX));
        Ok(all.into_iter().map(|v| {
            let gender = match v.gender.to_lowercase().as_str() { "male" | "nam" => "nam", "female" | "nữ" => "nữ", _ => "" };
            let region = if v.region.is_empty() { String::new() } else { format!("miền {}", v.region) };
            let traits: Vec<String> = [gender.to_string(), region].into_iter().filter(|s| !s.is_empty()).collect();
            VoiceInfo { label: format!("{} ({})", v.name, traits.join(", ")), id: v.id }
        }).collect())
    }

    /// Tải model nếu chưa có (khoảng 186 MB, một lần). Gọi nhiều lần cũng chỉ tải một.
    pub async fn fetch(self: &Arc<Self>) {
        {
            let mut state = self.state.lock().unwrap();
            if matches!(*state, VoiceState::Ready | VoiceState::Downloading) {
                return;
            }
            *state = VoiceState::Downloading;
        }
        let result = async {
            self.catalog()?;
            let options = DownloadOptions { include_base: false, include_q8_gguf: true, ..Default::default() };
            download_models_with_options(&self.home, &options).await?;
            if has_model(&self.home) { Ok(()) } else { Err("Tải xong nhưng thiếu tệp".to_string()) }
        }.await;
        *self.state.lock().unwrap() = match result {
            Ok(()) => VoiceState::Ready,
            Err(why) => VoiceState::Failed { why: why.chars().take(200).collect() },
        };
    }

    /// Nạp model vào RAM trước, để câu đầu tiên không phải chờ.
    pub fn warm(self: &Arc<Self>) {
        if self.state() == VoiceState::Ready {
            self.send(Job::Warm);
        }
    }

    /// `false` là không đọc được, nên dùng giọng khác.
    async fn speak(self: &Arc<Self>, text: &str, voice: &str, out: UnboundedSender<Sound>) -> bool {
        if self.state() != VoiceState::Ready {
            return false;
        }
        let (done, wait) = oneshot::channel();
        self.send(Job::Speak { text: text.into(), voice: voice.into(), out, done });
        wait.await.unwrap_or(false)
    }

    fn send(self: &Arc<Self>, job: Job) {
        let mut jobs = self.jobs.lock().unwrap();
        let _ = jobs.get_or_insert_with(|| self.spawn()).send(job);
    }

    /// Model nằm trọn trong một luồng riêng, đọc lần lượt từng câu.
    fn spawn(self: &Arc<Self>) -> mpsc::Sender<Job> {
        let (tx, rx) = mpsc::channel();
        let me = self.clone();
        std::thread::spawn(move || {
            let mut engine: Option<VieNeuEngine> = None;
            loop {
                let job = match rx.recv_timeout(KEEP_LOADED) {
                    Ok(job) => job,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        engine = None;
                        let Ok(job) = rx.recv() else { return };
                        job
                    }
                    Err(_) => return,
                };
                // Lỗi trong thư viện không được kéo cả app theo.
                let result = catch_unwind(AssertUnwindSafe(|| me.work(&mut engine, &job)))
                    .unwrap_or_else(|_| Err("Bộ đọc bị lỗi".into()));
                if let Err(why) = &result {
                    engine = None;
                    *me.state.lock().unwrap() = VoiceState::Failed { why: why.chars().take(200).collect() };
                }
                if let Job::Speak { done, .. } = job {
                    let _ = done.send(result.is_ok());
                }
            }
        });
        tx
    }

    fn work(&self, engine: &mut Option<VieNeuEngine>, job: &Job) -> Result<(), String> {
        if engine.is_none() {
            self.catalog()?;
            *engine = Some(VieNeuEngine::load_variant(&self.home, &ModelVariant::TurboQ8Gguf, 0, false)?);
        }
        let engine = engine.as_mut().expect("vừa nạp");
        let Job::Speak { text, voice, out, .. } = job else { return Ok(()) };
        if out.is_closed() {
            return Ok(());
        }
        let name = if engine.has_preset_voice(voice) { Some(voice.as_str()) } else { engine.default_voice_name() };
        let preset = engine.resolve_preset_voice(name).cloned().ok_or("Không có giọng đọc")?;
        let rate = engine.sample_rate();
        let mut rng = StdRng::seed_from_u64(7); // cùng câu thì đọc giống nhau
        let result = engine.infer_stream_text_with_voice(
            text, &preset.speaker_emb, preset.codes.as_deref(), None, &SynthParams::default(), &mut rng,
            |chunk| out.send(Sound { pcm: pcm16(chunk), rate }).map_err(|_| "đã dừng".to_string()),
        );
        if out.is_closed() { Ok(()) } else { result }
    }
}

fn pcm16(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect()
}

/// Giọng người dùng chọn.
pub struct LeeVoice {
    pub vieneu: Arc<Vieneu>,
    pub name: String,
}

#[async_trait]
impl Voice for LeeVoice {
    async fn speak(&self, text: &str, out: UnboundedSender<Sound>) {
        if self.name != SYSTEM && self.vieneu.speak(text, &self.name, out.clone()).await {
            return;
        }
        if let Some(pcm) = system(text).await {
            for part in pcm.chunks(24_000) {
                let _ = out.send(Sound { pcm: part.to_vec(), rate: 24_000 });
            }
        }
    }
}

/// Không đọc, chỉ hiện chữ.
pub struct Silent;
#[async_trait]
impl Voice for Silent {
    async fn speak(&self, _: &str, _: UnboundedSender<Sound>) {}
}

/// Chỗ kết thúc câu đầu tiên trong đoạn còn đang viết dở, để đọc ngay không chờ hết đoạn.
pub fn first_sentence(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let end = at + c.len_utf8();
        let gap = chars.peek().is_some_and(|(_, n)| n.is_whitespace());
        // Câu dài thì ngắt ở dấu phẩy cho kịp.
        let stops = c == '\n' || (gap && (".!?…".contains(c) || (c == ',' && at > 60)));
        if stops && text[..end].chars().any(char::is_alphanumeric) {
            return Some(end);
        }
    }
    None
}

/// Giọng tiếng Việt của macOS, 24 kHz. `None` khi máy không có.
#[cfg(target_os = "macos")]
async fn system(text: &str) -> Option<Vec<u8>> {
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
async fn system(_: &str) -> Option<Vec<u8>> {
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
    fn splits_sentences_and_lists_voices() {
        assert_eq!(first_sentence("Dạ. Em mở"), Some("Dạ.".len()));
        assert_eq!(first_sentence("Giá 3.5 triệu"), None);
        assert_eq!(first_sentence("... rồi"), None);
        assert_eq!(first_sentence("Xong."), None); // chưa chắc đã hết
        let home = std::env::temp_dir().join(format!("lee-voice-{}", std::process::id()));
        let v = Vieneu::new(home.clone());
        assert_eq!(v.state(), VoiceState::Missing);
        let voices = v.voices().unwrap();
        assert!(voices.len() == 33 && voices.iter().any(|v| v.id == "hai_dang" && v.label == "Hải Đăng (nam, miền Bắc)"), "{voices:?}");
        let _ = std::fs::remove_dir_all(home);
    }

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
