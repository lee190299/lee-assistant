//! Nghe tệp WAV (16 kHz, mono, PCM16) bằng model trên máy và in những gì nghe được theo thời gian.
//! cargo run --release -p oi-core --example try_ears -- src-tauri/models cau1.wav cau2.wav
use oi_core::{commands::{quick, HOT_PHRASES}, ears::{Ears, Heard}};
use std::{path::Path, time::{Duration, Instant}};

#[tokio::main]
async fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let ears = Ears::load(Path::new(&args.next().ok_or("thiếu thư mục model")?))?;
    for file in args {
        let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
        let mut samples: Vec<f32> = bytes[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let speech = samples.len() as f32 / 16000.0;
        samples.extend(vec![0.0; 48000]);
        println!("\n{file} ({speech:.1} giây)");
        let mut ear = ears.listen(HOT_PHRASES.iter().map(|s| s.to_string()).collect());
        let start = Instant::now();
        for (i, chunk) in samples.chunks(1280).enumerate() {
            tokio::time::sleep_until((start + Duration::from_millis(80) * i as u32).into()).await; // đúng tốc độ nói thật
            let _ = ear.audio.send(chunk.to_vec());
            while let Ok(heard) = ear.heard.try_recv() {
                if heard == Heard::Pause { println!("   {:+.2}s (ngừng nói)", start.elapsed().as_secs_f32() - speech); }
                let (kind, text) = match &heard { Heard::Partial(t) => ("  ", t), Heard::Final(t) => ("=>", t), Heard::Pause => continue };
                let job = quick(text, &[]).map(|q| format!("   [{} {}]", q.tool, q.args)).unwrap_or_default();
                println!("{kind} {:+.2}s {text}{job}", start.elapsed().as_secs_f32() - speech);
            }
        }
    }
    Ok(())
}
