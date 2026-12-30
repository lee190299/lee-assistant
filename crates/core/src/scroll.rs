//! Cuộn êm. Mỗi nhịp là một `await`, nên "dừng lại" có tác dụng ngay giữa chừng.
use crate::platform::Res;
use std::time::Duration;

/// Quãng đường (0..=total) đã đi tới thời điểm `t` (0..=1).
fn travelled(total: i32, t: f64, steady: bool) -> i32 {
    let t = t.clamp(0.0, 1.0);
    // Nhanh lúc đầu rồi chậm dần, giống vuốt trackpad.
    let eased = if steady { t } else { 1.0 - (1.0 - t).powi(3) };
    (total as f64 * eased).round() as i32
}

#[cfg(target_os = "macos")]
pub async fn run(window: isize, at: (i32, i32), direction: &str, pixels: i32, duration: Duration, steady: bool) -> Res<()> {
    use objc2_core_foundation::CGPoint;
    use objc2_core_graphics::{
        CGEvent, CGEventField, CGEventTapLocation, CGScrollEventUnit, CGWarpMouseCursorPosition,
    };
    use std::time::Instant;

    if !buadive_uia::ax::trusted() {
        return Err("Chưa có quyền Trợ năng".into());
    }
    let owner = buadive_uia::window_pid(window);
    let over = |(x, y)| buadive_uia::window_at(x, y).is_some_and(|(id, pid)| id == window || Some(pid) == owner);

    /// Trả con trỏ về chỗ cũ, kể cả khi bị dừng giữa chừng.
    struct Return(Option<(i32, i32)>);
    impl Drop for Return {
        fn drop(&mut self) {
            if let Some((x, y)) = self.0 {
                CGWarpMouseCursorPosition(CGPoint { x: x as f64, y: y as f64 });
            }
        }
    }
    // Con trỏ đã nằm trên trang thì để yên, đỡ giật.
    let here = buadive_cursor::cursor_pos();
    let _back = if here.is_some_and(over) {
        Return(None)
    } else if over(at) {
        CGWarpMouseCursorPosition(CGPoint { x: at.0 as f64, y: at.1 as f64 });
        tokio::time::sleep(Duration::from_millis(16)).await;
        Return(here)
    } else {
        return Err("Chỗ cần cuộn đang bị cửa sổ khác che".into());
    };

    let started = Instant::now();
    let mut frames = tokio::time::interval(Duration::from_millis(8));
    frames.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut sent = 0;
    loop {
        frames.tick().await;
        let t = started.elapsed().as_secs_f64() / duration.as_secs_f64().max(0.05);
        let now = travelled(pixels, t, steady);
        let step = now - sent;
        if step > 0 {
            sent = now;
            let (vertical, horizontal) = match direction {
                "up" => (step, 0),
                "down" => (-step, 0),
                "left" => (0, step),
                _ => (0, -step),
            };
            let event = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, vertical, horizontal, 0);
            // Đánh dấu là cuộn liên tục để trình duyệt không tự nhảy từng nấc.
            CGEvent::set_integer_value_field(event.as_deref(), CGEventField::ScrollWheelEventIsContinuous, 1);
            CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
        }
        if t >= 1.0 {
            return Ok(());
        }
    }
}

/// Windows và Linux nhận từng nấc bánh xe, nên chia nhỏ và rải đều theo thời gian.
#[cfg(not(target_os = "macos"))]
pub async fn run(window: isize, at: (i32, i32), direction: &str, pixels: i32, duration: Duration, steady: bool) -> Res<()> {
    const NOTCH: i32 = 100;
    let notches = (pixels / NOTCH).max(1);
    let started = tokio::time::Instant::now();
    let mut sent = 0;
    while sent < notches {
        let t = started.elapsed().as_secs_f64() / duration.as_secs_f64().max(0.05);
        let due = travelled(notches, t, steady).max(1);
        if due > sent {
            let (direction, step) = (direction.to_string(), due - sent);
            tokio::task::spawn_blocking(move || buadive_cursor::mouse_scroll(window, at, &direction, step))
                .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
            sent = due;
        }
        tokio::time::sleep(Duration::from_millis(16)).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::travelled;

    #[test]
    fn covers_the_distance_without_jumps() {
        for steady in [true, false] {
            let path: Vec<i32> = (0..=60).map(|i| travelled(600, i as f64 / 60.0, steady)).collect();
            assert_eq!((path[0], path[60]), (0, 600));
            assert!(path.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] <= 30), "{path:?}");
        }
    }
}
