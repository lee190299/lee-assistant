//! Đo giọng đọc trên máy này: lần đầu tải model, rồi in thời gian ra tiếng đầu tiên.
//! cargo run --release -p oi-core --example try_voice -- hai_dang "Chào bạn, mình là Lee."
use oi_core::voice::{LeeVoice, Vieneu, Voice, VoiceState};
use std::time::Instant;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let vieneu = Vieneu::new("target/voice".into());
    vieneu.fetch().await;
    if vieneu.state() != VoiceState::Ready {
        return println!("{:?}", vieneu.state());
    }
    let name = args.first().cloned().unwrap_or("hai_dang".into());
    let text = args.get(1).cloned().unwrap_or("Chào bạn, mình là Lee. Mình giúp gì được cho bạn?".into());
    let voice = LeeVoice { vieneu, name };
    for round in ["lần đầu (có nạp model)", "lần sau"] {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<oi_core::voice::Sound>();
        let start = Instant::now();
        let read = async {
            let (mut first, mut seconds) = (None, 0.0);
            while let Some(s) = rx.recv().await {
                first.get_or_insert(start.elapsed());
                seconds += s.pcm.len() as f32 / 2.0 / s.rate as f32;
            }
            (first, seconds)
        };
        let ((), (first, seconds)) = tokio::join!(voice.speak(&text, tx), read);
        println!("{round}: tiếng đầu sau {first:.2?}, xong {:.2?} cho {seconds:.1} giây tiếng", start.elapsed());
    }
}
