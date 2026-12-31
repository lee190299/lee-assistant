//! Chế độ nghe trên máy: lệnh ngắn làm ngay, câu phức tạp mới gửi (dạng chữ) cho Gemini.
use crate::{
    agent,
    commands::{self, Quick, HOT_PHRASES},
    ears::{Ear, Ears, Heard},
    session::{self, execute, next_id, Confirmations, Input, SessionConfig, Ui, UiEvent},
    tools::Toolbox,
};
use crate::apps::{normalize, App};
use base64::Engine;
use std::{sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc}, time::Duration};
use tokio::{sync::mpsc, task::{AbortHandle, JoinSet}, time::Instant};
use tokio_util::sync::CancellationToken;

/// Khi còn đang nói, câu dở đổi khoảng 0,4 giây một lần. Đứng yên lâu hơn thế thì lệnh đã trọn,
/// khỏi chờ chốt câu.
const SETTLED: Duration = Duration::from_millis(550);

struct Cloud {
    id: u64,
    input: mpsc::Sender<Input>,
    stop: CancellationToken,
    /// Gemini đang trả lời thành tiếng, và phần còn lại của lượt đó phải bỏ vì người dùng đã chen ngang.
    talking: Arc<AtomicBool>,
    hushed: Arc<AtomicBool>,
}

/// Lệnh đã làm từ câu dở.
struct Early { said: String, job: Quick }

struct Local {
    cfg: SessionConfig,
    tools: Toolbox,
    ui: Ui,
    confirms: Arc<Confirmations>,
    apps: Vec<App>,
    cloud: Option<Cloud>,
    /// Phiên Gemini đã đóng, kèm lỗi nếu có.
    ended: mpsc::UnboundedSender<(u64, Option<String>)>,
    jobs: JoinSet<()>,
    running: Vec<(u64, AbortHandle)>,
}

fn samples(base64_pcm: &str) -> Vec<f32> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(base64_pcm).unwrap_or_default();
    bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect()
}

/// Tên app trên máy và các cụm lệnh, để model nghe đúng hơn.
pub fn names(apps: &[App]) -> Vec<String> {
    let mut all: Vec<String> = HOT_PHRASES.iter().map(|s| s.to_string()).collect();
    all.extend(apps.iter().map(|a| a.name.clone()).filter(|n| n.chars().count() <= 24 && !HOT_PHRASES.contains(&n.as_str())).take(150));
    all
}

pub async fn run_with_ears(
    cfg: SessionConfig, tools: Toolbox, ui: Ui, input: mpsc::Receiver<Input>,
    confirms: Arc<Confirmations>, stop: CancellationToken, ears: Ears,
) {
    let apps = tools.installed_apps().await;
    let ear = ears.listen(names(&apps));
    run(cfg, tools, ui, input, confirms, stop, ear, apps).await;
}

#[allow(clippy::too_many_arguments)]
pub async fn run(
    cfg: SessionConfig, tools: Toolbox, ui: Ui, mut input: mpsc::Receiver<Input>,
    confirms: Arc<Confirmations>, stop: CancellationToken, mut ear: Ear, apps: Vec<App>,
) {
    let (ended, mut cloud_ended) = mpsc::unbounded_channel();
    let idle_after = cfg.idle_after;
    let mut me = Local { cfg, tools, ui: ui.clone(), confirms, apps, cloud: None, ended, jobs: JoinSet::new(), running: Vec::new() };
    if let Some(mind) = me.cfg.mind.clone() {
        let system = agent::system(&me.cfg, &me.tools);
        me.jobs.spawn(async move { mind.warm(&system).await });
    }
    ui(UiEvent::Listening);

    let mut last_activity = Instant::now();
    let mut check_at = last_activity + idle_after;
    // Câu dở là một lệnh, đang chờ đứng yên.
    let mut waiting: Option<(String, Instant)> = None;
    let mut early: Option<Early> = None;
    let (mut hushed, mut stopped) = (false, false); // đã ngắt lời, đã dừng việc trong câu này
    let reason = loop {
        while me.jobs.try_join_next().is_some() {}
        me.running.retain(|(_, job)| !job.is_finished());
        let wake_at = waiting.as_ref().map_or(check_at, |(_, at)| check_at.min(*at));
        tokio::select! {
            _ = stop.cancelled() => break None,
            Some(item) = input.recv() => match item {
                Input::Audio(data) => { let _ = ear.audio.send(samples(&data)); }
                Input::Text(text) => {
                    last_activity = Instant::now();
                    me.act_on(&text, None, true).await;
                }
                Input::Cancel => me.cancel(),
            },
            heard = ear.heard.recv() => match heard {
                None => break Some("Phần nghe trên máy đã dừng đột ngột"),
                Some(Heard::Partial(text)) => {
                    last_activity = Instant::now();
                    ui(UiEvent::Hearing { text: text.clone() });
                    // Một tiếng lẻ có thể là ho hoặc tiếng vọng, chưa đủ để ngắt lời.
                    if !hushed && (text.contains(' ') || commands::is_stop(&text)) {
                        hushed = true;
                        me.hush();
                    }
                    if commands::is_stop(&text) {
                        waiting = None;
                        if !stopped { me.cancel(); }
                        stopped = true;
                    } else if early.is_none() && waiting.as_ref().is_none_or(|(old, _)| normalize(old) != normalize(&text)) {
                        waiting = commands::quick(&text, &me.apps)
                            .filter(|q| q.tool != "quit_app") // phải hỏi, nên chờ nghe trọn câu
                            .map(|_| (text, Instant::now() + SETTLED));
                    }
                }
                // Hết tiếng là đủ biết lệnh ngắn đã trọn, khỏi chờ thêm.
                Some(Heard::Pause) => if let Some((_, at)) = &mut waiting { *at = Instant::now(); },
                Some(Heard::Final(text)) => {
                    last_activity = Instant::now();
                    waiting = None;
                    (hushed, stopped) = (false, false);
                    ui(UiEvent::Hearing { text: String::new() });
                    ui(UiEvent::UserText { text: text.clone() });
                    ui(UiEvent::TurnComplete);
                    let early = early.take();
                    if commands::is_stop(&text) { me.cancel(); } else { me.act_on(&text, early, false).await; }
                }
            },
            Some((id, error)) = cloud_ended.recv() => {
                if me.cloud.as_ref().is_some_and(|c| c.id == id) { me.cloud = None; }
                if let Some(text) = error { ui(UiEvent::Notice { text, error: true }); }
            },
            _ = tokio::time::sleep_until(wake_at) => {
                let now = Instant::now();
                if waiting.as_ref().is_some_and(|(_, at)| *at <= now) {
                    let said = waiting.take().expect("vừa kiểm tra").0;
                    if let Some(job) = me.quick(&said).await {
                        me.start(&job);
                        early = Some(Early { said, job });
                    }
                }
                if now >= last_activity + idle_after && me.cloud.is_none() && me.running.is_empty() {
                    break Some("Tạm nghỉ vì không nghe thấy gì");
                }
                check_at = (last_activity + idle_after).max(now + Duration::from_secs(1).min(idle_after));
            }
        }
    };
    if let Some(cloud) = me.cloud.take() {
        cloud.stop.cancel();
    }
    drop(me);
    ui(UiEvent::Ended { reason: reason.map(String::from), error: reason.is_some_and(|r| r.contains("đột ngột")) });
}

impl Local {
    /// Lệnh ngắn làm được ngay trong hoàn cảnh hiện tại.
    async fn quick(&self, text: &str) -> Option<Quick> {
        let q = commands::quick(text, &self.apps)?;
        (!q.in_page || self.tools.in_web_page().await).then_some(q)
    }

    async fn act_on(&mut self, text: &str, early: Option<Early>, typed: bool) {
        if commands::is_stop(text) {
            return self.cancel();
        }
        if let Some(q) = commands::quick(text, &self.apps) {
            if early.as_ref().is_some_and(|e| e.job == q) {
                return;
            }
            if let Some(q) = self.quick(text).await {
                return self.start(&q);
            }
        }
        if !typed && self.cloud.is_none() && commands::is_filler(text) {
            return;
        }
        match early {
            Some(e) => self.ask_cloud(text, &format!("{text}\n(Máy đã tự làm phần: “{}”. Chỉ làm phần còn lại.)", e.said)).await,
            None => self.ask_cloud(text, text).await,
        }
    }

    fn start(&mut self, q: &Quick) {
        let (id, q) = (next_id(), q.clone());
        let (tools, ui, confirms, wait) = (self.tools.clone(), self.ui.clone(), self.confirms.clone(), self.cfg.confirm_within);
        let job = self.jobs.spawn(async move {
            let _ = execute(&tools, &ui, &confirms, wait, id, q.tool, &q.args).await;
        });
        self.running.push((id, job));
    }

    fn cancel(&mut self) {
        for (id, job) in self.running.drain(..) {
            if !job.is_finished() {
                job.abort();
                self.confirms.answer(id, false);
                (self.ui)(UiEvent::ToolFinished { id, ok: false, message: "Đã dừng theo lời bạn".into() });
            }
        }
        if let Some(cloud) = &self.cloud {
            let _ = cloud.input.try_send(Input::Cancel);
        }
        self.hush();
    }

    /// Im ngay, bỏ phần đang nói dở.
    fn hush(&self) {
        if let Some(c) = &self.cloud {
            if c.talking.load(Relaxed) { c.hushed.store(true, Relaxed); }
        }
        (self.ui)(UiEvent::Interrupted);
    }

    async fn ask_cloud(&mut self, said: &str, text: &str) {
        if self.cfg.mind.is_none() && self.cfg.api_key.is_empty() {
            let text = format!("“{said}” không phải lệnh ngắn nên cần Gemini. Hãy thêm API key hoặc chọn model khác trong Cài đặt.");
            return (self.ui)(UiEvent::Notice { text, error: false });
        }
        if let Some(cloud) = &self.cloud {
            if cloud.input.send(Input::Text(text.into())).await.is_ok() {
                return;
            }
        }
        let (tx, rx) = mpsc::channel(32);
        let _ = tx.send(Input::Text(text.into())).await;
        let stop = CancellationToken::new();
        let (id, talking, hushed) = (next_id(), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        self.cloud = Some(Cloud { id, input: tx, stop: stop.clone(), talking: talking.clone(), hushed: hushed.clone() });
        let (ui, ended) = (self.ui.clone(), self.ended.clone());
        // Phiên Gemini mở và nghỉ theo nhu cầu; người dùng chỉ thấy Lee vẫn đang nghe.
        let ui: Ui = Arc::new(move |event| match event {
            UiEvent::Connecting | UiEvent::Listening => {}
            UiEvent::Ended { reason, error } => { let _ = ended.send((id, reason.filter(|_| error))); }
            UiEvent::Audio { .. } => {
                talking.store(true, Relaxed);
                if !hushed.load(Relaxed) { ui(event); }
            }
            UiEvent::TurnComplete | UiEvent::Interrupted => {
                talking.store(false, Relaxed);
                hushed.store(false, Relaxed);
                ui(event);
            }
            other => ui(other),
        });
        let (cfg, tools, confirms) = (self.cfg.clone(), self.tools.clone(), self.confirms.clone());
        match cfg.mind.clone() {
            Some(mind) => tokio::spawn(agent::run(cfg, mind, tools, ui, rx, confirms, stop)),
            None => tokio::spawn(session::run(cfg, tools, ui, rx, confirms, stop)),
        };
    }
}
