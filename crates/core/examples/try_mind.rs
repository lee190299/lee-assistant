//! Hỏi thử một model. Không kèm tham số thì liệt kê những gì máy đang có.
//! cargo run -p oi-core --example try_mind -- codex "" "" "xin chào"
//! cargo run -p oi-core --example try_mind -- openai-byok qwen3 http://localhost:11434/v1 "xin chào"
//! API key (nếu cần) lấy từ biến môi trường LEE_KEY.
use oi_core::mind::{providers, EngineMind, Mind};
use std::time::Instant;

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [id, model, url, prompts @ ..] = args.as_slice() else {
        for p in providers(true).await {
            println!("{:<15} cài: {:<5} đăng nhập: {:?}  {}\n    {}", p.id, p.installed, p.signed_in, p.todo, p.models.join(", "));
        }
        return Ok(());
    };
    let mind = EngineMind::new(id, model, url, &std::env::var("LEE_KEY").unwrap_or_default())?;
    let system = "Bạn là trợ lý tên Lee. Chỉ trả về JSON {\"say\":\"...\"}";
    let start = Instant::now();
    mind.warm(system).await;
    println!("khởi động {:.1?}", start.elapsed());
    for (i, prompt) in prompts.iter().enumerate() {
        let start = Instant::now();
        println!("{:?} sau {:.1?}", mind.turn(system, prompt, None, i == 0).await, start.elapsed());
    }
    mind.close().await;
    Ok(())
}
