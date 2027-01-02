//! Thử nối Home Assistant. Không kèm câu nào thì liệt kê thiết bị; có câu thì LÀM THẬT (việc cần hỏi sẽ bị bỏ qua).
//! HA_TOKEN=... cargo run -p oi-core --example try_home -- http://homeassistant.local:8123 "bật đèn phòng khách"
use oi_core::home::{quick, Home};

#[tokio::main]
async fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let home = Home::new(&args.next().ok_or("thiếu địa chỉ")?, &std::env::var("HA_TOKEN").unwrap_or_default())?;
    let said: Vec<String> = args.collect();
    if said.is_empty() {
        println!("{}", home.describe().await?);
    }
    home.refresh().await?;
    for s in said {
        let Some(q) = quick(&s, &home.devices()) else { println!("{s} → không phải lệnh ngắn, sẽ hỏi AI"); continue };
        let order = home.order(q.args["device"].as_str().unwrap_or_default(), q.args["action"].as_str().unwrap_or_default(), q.args["value"].as_i64()).await;
        match order {
            Ok(o) if o.ask() => println!("{s} → {} (phải hỏi trước)", o.label()),
            Ok(o) => println!("{s} → {} → {:?}", o.label(), home.run(&o).await),
            Err(e) => println!("{s} → {e}"),
        }
    }
    Ok(())
}
