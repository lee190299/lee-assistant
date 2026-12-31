//! Nghe tiếng Việt ngay trên máy bằng TinyASR. Âm thanh không rời khỏi máy.
use crate::platform::Res;
use std::{io::Read, path::Path, sync::{mpsc, Arc}};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Câu đang nói dở; thay thế bản trước đó.
    Partial(String),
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
            let started = std::time::Instant::now();
            let options = tinyasr::Options { clock: Some(Box::new(move || started.elapsed().as_secs_f64())), ..Default::default() };
            let Ok(mut session) = tinyasr::Session::new(&models, "vi", options) else { return };
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            session.set_context_phrases(&names, 0.0);
            // Model chốt dần từng khúc của câu dài; câu chỉ xong khi không còn chữ nào để ngỏ.
            let mut settled: Vec<tinyasr::Word> = Vec::new();
            while let Ok(mut samples) = incoming.recv() {
                samples.extend(incoming.try_iter().flatten()); // máy bận thì gộp lại cho kịp
                for event in session.push(&samples) {
                    let message = match event {
                        tinyasr::Event::Commit(words) => {
                            settled.extend(words);
                            continue;
                        }
                        tinyasr::Event::Partial { open, tail } if open.is_empty() && tail.is_empty() => {
                            if settled.is_empty() { continue; }
                            Heard::Final(join(&std::mem::take(&mut settled)))
                        }
                        tinyasr::Event::Partial { open, tail } => Heard::Partial(join(&[settled.clone(), open, tail].concat())),
                        _ => continue,
                    };
                    if tx.send(message).is_err() {
                        return;
                    }
                }
            }
        });
        Ear { audio, heard }
    }
}
