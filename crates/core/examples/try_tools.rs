//! Thử công cụ không cần Gemini hay micro. Mỗi dòng: tên công cụ, rồi tham số JSON.
//!   echo 'read_screen' | cargo run -p oi-core --example try_tools
//! Dòng `sleep 3` để kịp chuyển sang cửa sổ cần thử. Việc nguy hiểm sẽ hỏi y/n.
//! Viết "id":"=Gửi" để tự tìm mã của nút tên Gửi trong lần đọc trước.
use oi_core::{platform, screen::Desktop, tools::Toolbox};
use std::{io::{self, BufRead, Write}, sync::Arc, time::Duration};

#[tokio::main]
async fn main() {
    let tools = Toolbox::new(platform::current(), Arc::new(Desktop::default()));
    let mut lines = io::stdin().lock().lines().map_while(Result::ok);
    let mut seen = String::new();
    while let Some(line) = lines.next() {
        let (name, args) = line.trim().split_once(' ').unwrap_or((line.trim(), "{}"));
        if name == "sleep" {
            tokio::time::sleep(Duration::from_secs(args.parse().unwrap_or(1))).await;
            continue;
        }
        let mut args: serde_json::Value = serde_json::from_str(args).unwrap_or_default();
        if let Some(wanted) = args["id"].as_str().and_then(|i| i.strip_prefix('=')) {
            let quoted = format!("\"{wanted}\"");
            let id = seen.lines().find(|l| l.contains(&quoted)).and_then(|l| l.split(' ').find(|w| w.starts_with('e')));
            args["id"] = id.unwrap_or("e0").into();
        }
        println!("\n> {line}");
        let result = match tools.plan(name, &args).await {
            Err(e) => Err(e),
            Ok(plan) => {
                print!("[{}]", plan.action.label());
                if plan.ask {
                    print!(" Đồng ý? (y/n) ");
                }
                let _ = io::stdout().flush();
                if plan.ask && lines.next().as_deref() != Some("y") {
                    println!(" bỏ qua");
                    continue;
                }
                tools.perform(&plan.action).await
            }
        };
        match result {
            Ok(text) => {
                println!(" OK\n{text}");
                seen = text;
            }
            Err(e) => println!(" LỖI: {e}"),
        }
    }
}
