//! Nghe tiếng Việt ngay trên máy bằng TinyASR. Âm thanh không rời khỏi máy.
use crate::platform::Res;
use std::{io::Read, path::Path, sync::{mpsc, Arc}};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Câu đang nói dở; thay thế bản trước đó.
    Partial(String),
    /// Người nói vừa ngừng, câu dở có thể đã trọn.
    Pause,
    /// Câu đã chốt.
    Final(String),
}

/// Một tai đang nghe. Bỏ `audio` đi là luồng nghe tự kết thúc.
pub struct Ear {
    pub audio: mpsc::Sender<Vec<f32>>,
    pub heard: UnboundedReceiver<Heard>,
}

#[derive(Clone)]
pub struct Ears(Arc<tinyasr::Models>);

fn unzip(path: &Path) -> Res<Vec<u8>> {
    let file = std::fs::File::open(path).map_err(|e| format!("Thiếu model nghe {}: {e}", path.display()))?;
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(file).read_to_end(&mut data).map_err(|e| format!("Model nghe bị hỏng: {e}"))?;
    Ok(data)
}

fn join(words: &[tinyasr::Word]) -> String {
    let mut text = String::new();
    for w in words {
        if !w.join && !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&w.text);
    }
    text
}

/// Im lặng (giây) đủ để model đã nghe lại trọn câu dở.
const PAUSE: f32 = 0.4;

/// Im lặng bao lâu thì coi là nói xong. Câu còn lửng thì chờ thêm.
fn patience(text: &str) -> f32 {
    const DANGLING: &[&str] = &[
        "rồi", "và", "thì", "là", "mà", "nhưng", "hoặc", "hay", "với", "cho", "của", "để", "vì", "nếu", "khi", "ở", "từ", "đến", "trong",
        "bằng", "các", "những", "một", "cái", "à", "ừ", "ờ", "ừm", "tên", "nội", "tìm", "mở", "nhắn", "gửi", "bảo", "viết", "ghi", "gõ",
    ];
    let bare = text.trim_end_matches(['.', ',', '…', ' ']);
    let last = bare.rsplit(' ').next().unwrap_or_default().to_lowercase();
    if DANGLING.contains(&last.as_str()) || text.ends_with(',') || text.ends_with("...") {
        1.4
    } else {
        0.64
    }
}

/// Phòng yên thì cho model nghỉ, vì Lee có thể chờ gọi cả ngày. Chỉ so độ to, nên rất nhẹ.
struct Gate {
    /// Độ ồn nền của phòng, tự theo dõi.
    floor: f32,
    /// Nửa giây gần nhất, để không mất chữ đầu câu khi mở lại.
    recent: std::collections::VecDeque<Vec<f32>>,
}

impl Gate {
    fn new() -> Self {
        Self { floor: 0.01, recent: Default::default() }
    }

    /// Trả tiếng cần đưa cho model; rỗng là cứ nghỉ. `resting`: model không dở câu nào.
    fn pass(&mut self, samples: Vec<f32>, resting: bool) -> Vec<f32> {
        let loud = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt();
        let wakes = loud > (self.floor * 1.8).max(0.0008);
        // Nền giảm theo ngay, tăng thì từ từ (gấp đôi sau khoảng 6 giây ồn đều).
        self.floor = if loud < self.floor { self.floor * 0.7 + loud * 0.3 } else { (self.floor * 1.01).max(1e-5) };
        if resting && !wakes {
            self.recent.push_back(samples);
            if self.recent.len() > 7 { self.recent.pop_front(); }
            return Vec::new();
        }
        let mut all: Vec<f32> = self.recent.drain(..).flatten().collect();
        all.extend(samples);
        all
    }
}

/// Im lặng từng này giây mà không dở câu nào thì model được nghỉ.
const REST: f32 = 1.5;

impl Ears {
    pub fn load(dir: &Path) -> Res<Self> {
        let (asr, vad) = (unzip(&dir.join("vi.tzf.gz"))?, unzip(&dir.join("silero_vad.onnx.gz"))?);
        let mut models = tinyasr::Models::load(tinyasr::Files { asr: &asr, vad: &vad })?;
        models.set_threads(std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4));
        Ok(Self(Arc::new(models)))
    }

    /// `names` là những từ dễ nghe nhầm, như tên ứng dụng.
    pub fn listen(&self, names: Vec<String>) -> Ear {
        let (audio, incoming) = mpsc::channel::<Vec<f32>>();
        let (tx, heard) = unbounded_channel();
        let models = self.0.clone();
        std::thread::spawn(move || {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let started = std::time::Instant::now();
            let open = || {
                let options = tinyasr::Options { clock: Some(Box::new(move || started.elapsed().as_secs_f64())), ..Default::default() };
                let mut session = tinyasr::Session::new(&models, "vi", options).ok()?;
                session.set_context_phrases(&names, 0.0);
                Some(session)
            };
            let Some(mut session) = open() else { return };
            // Model chốt dần từng khúc của câu dài; câu chỉ xong khi không còn chữ nào để ngỏ.
            let mut settled: Vec<tinyasr::Word> = Vec::new();
            let (mut latest, mut paused) = (String::new(), false);
            let mut gate = Gate::new();
            while let Ok(mut samples) = incoming.recv() {
                samples.extend(incoming.try_iter().flatten()); // máy bận thì gộp lại cho kịp
                let resting = session.quiet() >= REST && latest.is_empty() && settled.is_empty();
                let samples = gate.pass(samples, resting);
                if samples.is_empty() {
                    continue;
                }
                let mut news = Vec::new();
                for event in session.push(&samples) {
                    match event {
                        tinyasr::Event::Commit(words) => settled.extend(words),
                        tinyasr::Event::Partial { open, tail } if open.is_empty() && tail.is_empty() => {
                            latest.clear();
                            if !settled.is_empty() {
                                news.push(Heard::Final(join(&std::mem::take(&mut settled))));
                            }
                        }
                        tinyasr::Event::Partial { open, tail } => {
                            latest = join(&[settled.clone(), open, tail].concat());
                            news.push(Heard::Partial(latest.clone()));
                        }
                        _ => {}
                    }
                }
                // Model tiếng Việt không có phần đoán hết câu, tự nó chờ im lặng tới 1,6 giây. Lee tự quyết sớm hơn:
                // sau 0,32 giây im lặng model đã nghe lại trọn câu, nên chữ lúc này là chữ cuối cùng.
                let quiet = session.quiet();
                if quiet < PAUSE {
                    paused = false;
                } else if !latest.is_empty() {
                    if !paused {
                        paused = true;
                        news.push(Heard::Pause);
                    }
                    if quiet >= patience(&latest) {
                        settled.clear();
                        news.push(Heard::Final(std::mem::take(&mut latest)));
                        let Some(next) = open() else { return };
                        session = next;
                    }
                }
                if news.into_iter().any(|heard| tx.send(heard).is_err()) {
                    return;
                }
            }
        });
        Ear { audio, heard }
    }
}

#[cfg(test)]
mod tests {
    use super::{patience, Gate};

    #[test]
    fn rests_in_a_quiet_room_and_keeps_the_first_word() {
        let noise = |level: f32| vec![level; 1280];
        let mut gate = Gate::new();
        for _ in 0..60 { gate.pass(noise(0.002), true); }
        assert!(gate.pass(noise(0.002), true).is_empty());
        assert_eq!(gate.pass(noise(0.01), true).len(), 1280 * 8); // kèm nửa giây trước đó
        assert_eq!(gate.pass(noise(0.002), false).len(), 1280); // đang dở câu thì không bỏ gì
        for _ in 0..200 { gate.pass(noise(0.02), true); } // quạt bật lên: quen dần rồi lại nghỉ
        assert!(gate.pass(noise(0.02), true).is_empty());
    }

    #[test]
    fn waits_longer_for_unfinished_thoughts() {
        assert!(patience("Mở Zalo rồi") > 1.0 && patience("Nhắn mẹ là.") > 1.0 && patience("Tìm") > 1.0);
        assert!(patience("Mai trời có mưa không?") < 0.7 && patience("Mở Zalo.") < 0.7);
    }
}
