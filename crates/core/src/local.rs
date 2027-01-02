//! Chế độ nghe trên máy: lệnh ngắn làm ngay, câu phức tạp mới gửi (dạng chữ) cho Gemini.
use crate::{
    agent,
    commands::{self, Quick, HOT_PHRASES},
    ears::{Ear, Ears, Heard},
    home,
    session::{self, execute, next_id, Confirmations, Input, SessionConfig, Ui, UiEvent},
    tools::Toolbox,
    wake::{self, Call},
};
use crate::apps::{normalize, App};
use base64::Engine;
use std::{collections::HashSet, sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc, Mutex}, time::Duration};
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

/// Lee có đang bận không, để biết khi nào được quay lại chờ gọi.
struct Pulse {
    tools: HashSet<u64>,
    /// Đang đợi model trả lời.
    asking: bool,
    /// Lúc mọi thứ yên trở lại; nằm ở tương lai khi tiếng còn đang phát.
    calm: Instant,
}

impl Pulse {
    fn touch(&mut self) {
        self.calm = self.calm.max(Instant::now());
    }
    fn watch(&mut self, event: &UiEvent) {
        match event {
            UiEvent::Confirm { id, .. } | UiEvent::ToolStarted { id, .. } => { self.tools.insert(*id); }
            UiEvent::ToolFinished { id, .. } => { self.tools.remove(id); }
            UiEvent::Audio { data, rate } => {
                self.touch();
                self.calm += Duration::from_secs_f64(data.len() as f64 * 0.375 / (*rate).max(1) as f64);
                return;
            }
            UiEvent::Interrupted => self.calm = Instant::now(),
            _ => {}
        }
        self.touch();
    }
}

struct Local {
    pulse: Arc<Mutex<Pulse>>,
    asleep: bool,
    warmed: bool,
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
    let mut words = names(&apps);
    if let Some(home) = tools.home() {
        // Nhà không trả lời thì vẫn nghe bình thường, chỉ thiếu lệnh về thiết bị.
        let _ = tokio::time::timeout(Duration::from_secs(3), home.refresh()).await;
        words.extend(home.devices().into_iter().flat_map(|d| [d.name, d.area]).filter(|n| !n.is_empty() && n.chars().count() <= 24).take(120));
    }
    let ear = ears.listen(words);
    run(cfg, tools, ui, input, confirms, stop, ear, apps).await;
}

#[allow(clippy::too_many_arguments)]
pub async fn run(
    cfg: SessionConfig, tools: Toolbox, ui: Ui, mut input: mpsc::Receiver<Input>,
    confirms: Arc<Confirmations>, stop: CancellationToken, mut ear: Ear, apps: Vec<App>,
) {
    let (ended, mut cloud_ended) = mpsc::unbounded_channel();
    let idle_after = cfg.idle_after;
    let nap = cfg.wake.clone();
    let pulse = Arc::new(Mutex::new(Pulse { tools: HashSet::new(), asking: false, calm: Instant::now() }));
    let ui: Ui = {
        let pulse = pulse.clone();
        Arc::new(move |event| {
            pulse.lock().unwrap().watch(&event);
            ui(event);
        })
    };
    let mut me = Local {
        pulse, asleep: false, warmed: false,
        cfg, tools, ui: ui.clone(), confirms, apps, cloud: None, ended, jobs: JoinSet::new(), running: Vec::new(),
    };
    if nap.as_ref().is_some_and(|w| w.asleep) { me.sleep() } else { me.awaken(false) }

    let mut last_activity = Instant::now();
    let mut check_at = last_activity + Duration::from_secs(1).min(idle_after);
    // Câu dở là một lệnh, đang chờ đứng yên.
    let mut waiting: Option<(String, Instant)> = None;
    let mut early: Option<Early> = None;
    let (mut hushed, mut stopped) = (false, false); // đã ngắt lời, đã dừng việc trong câu này
    // Câu đang nghe lúc chờ gọi, và câu này có phải câu vừa gọi dậy không.
    let (mut murmur, mut by_this) = (String::new(), false);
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
                    if me.asleep { me.awaken(false); }
                    me.act_on(&text, None, true).await;
                }
                Input::Cancel => me.cancel(),
                Input::Wake => {
                    last_activity = Instant::now();
                    if me.asleep { me.awaken(true); }
                }
            },
            heard = ear.heard.recv() => match heard {
                None => break Some("Phần nghe trên máy đã dừng đột ngột"),
                Some(Heard::Partial(text)) => {
                    let call = me.called(&text);
                    if me.asleep {
                        murmur = text.clone();
                        if !call.as_ref().is_some_and(|c| c.sure) { continue; }
                        me.awaken(true);
                        by_this = true;
                    }
                    let text = call.map_or(text, |c| c.rest);
                    if text.is_empty() { continue; }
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
                        waiting = me.understand(&text)
                            .filter(|q| q.tool != "quit_app" && q.args["action"] != "unlock") // phải hỏi, nên chờ nghe trọn câu
                            .map(|_| (text, Instant::now() + SETTLED));
                    }
                }
                // Hết tiếng là đủ biết lệnh ngắn đã trọn, khỏi chờ thêm.
                Some(Heard::Pause) => {
                    if me.asleep && me.called(&murmur).is_some() {
                        last_activity = Instant::now();
                        me.awaken(true);
                        by_this = true;
                    }
                    if let Some((_, at)) = &mut waiting { *at = Instant::now(); }
                }
                Some(Heard::Final(text)) => {
                    waiting = None;
                    (hushed, stopped) = (false, false);
                    murmur.clear();
                    let call = me.called(&text);
                    if me.asleep {
                        if call.is_none() {
                            if wake::lesson(&text).is_some() { ui(UiEvent::Overheard { text }); }
                            continue;
                        }
                        me.awaken(true);
                    } else if std::mem::take(&mut by_this) && call.is_none() {
                        // Nghe trọn câu thì hoá ra không phải gọi.
                        early = None;
                        me.sleep();
                        continue;
                    }
                    by_this = false;
                    last_activity = Instant::now();
                    ui(UiEvent::Hearing { text: String::new() });
                    let text = call.map_or(text, |c| c.rest);
                    if normalize(&text).is_empty() { early = None; continue; }
                    ui(UiEvent::UserText { text: text.clone() });
                    ui(UiEvent::TurnComplete);
                    let early = early.take();
                    if nap.is_some() && wake::is_goodbye(&text) {
                        me.cancel();
                        me.sleep();
                    } else if commands::is_stop(&text) { me.cancel(); } else { me.act_on(&text, early, false).await; }
                }
            },
            Some((id, error)) = cloud_ended.recv() => {
                if me.cloud.as_ref().is_some_and(|c| c.id == id) {
                    me.cloud = None;
                    me.pulse.lock().unwrap().asking = false;
                }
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
                if let Some(nap) = &nap {
                    if !me.asleep && waiting.is_none() && now >= last_activity + nap.attention && me.calm_for(nap.attention) {
                        me.sleep();
                    }
                } else if now >= last_activity + idle_after && me.cloud.is_none() && me.running.is_empty() {
                    break Some("Tạm nghỉ vì không nghe thấy gì");
                }
                check_at = now + Duration::from_secs(1).min(idle_after);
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
    /// Lệnh ngắn hiểu được ngay trên máy: thiết bị trong nhà trước, rồi tới máy tính.
    fn understand(&self, text: &str) -> Option<Quick> {
        self.tools.home().and_then(|h| home::quick(text, &h.devices())).or_else(|| commands::quick(text, &self.apps))
    }

    fn called(&self, text: &str) -> Option<Call> {
        let wake = self.cfg.wake.as_ref()?;
        wake::called(text, &wake.learned, |rest| self.understand(rest).is_some())
    }

    fn sleep(&mut self) {
        self.asleep = true;
        (self.ui)(UiEvent::Hearing { text: String::new() });
        (self.ui)(UiEvent::Standby);
    }

    /// `called`: được gọi dậy, nên báo cho người dùng biết.
    fn awaken(&mut self, called: bool) {
        self.asleep = false;
        if called { (self.ui)(UiEvent::Woke); }
        (self.ui)(UiEvent::Listening);
        if let Some(home) = self.tools.home().cloned() {
            self.jobs.spawn(async move { let _ = home.refresh().await; }); // có thể vừa thêm thiết bị
        }
        if let Some(mind) = self.cfg.mind.clone().filter(|_| !self.warmed) {
            self.warmed = true;
            let system = agent::system(&self.cfg, &self.tools);
            self.jobs.spawn(async move { mind.warm(&system).await });
        }
    }

    fn calm_for(&self, time: Duration) -> bool {
        let p = self.pulse.lock().unwrap();
        !p.asking && p.tools.is_empty() && Instant::now() >= p.calm + time
    }

    /// Lệnh ngắn làm được ngay trong hoàn cảnh hiện tại.
    async fn quick(&self, text: &str) -> Option<Quick> {
        let q = self.understand(text)?;
        (!q.in_page || self.tools.in_web_page().await).then_some(q)
    }

    async fn act_on(&mut self, text: &str, early: Option<Early>, typed: bool) {
        if commands::is_stop(text) {
            return self.cancel();
        }
        if let Some(q) = self.understand(text) {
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
        self.pulse.lock().unwrap().asking = false;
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
        self.pulse.lock().unwrap().asking = true;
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
        let (ui, ended, pulse) = (self.ui.clone(), self.ended.clone(), self.pulse.clone());
        // Phiên Gemini mở và nghỉ theo nhu cầu; người dùng chỉ thấy Lee vẫn đang nghe.
        let ui: Ui = Arc::new(move |event| match event {
            UiEvent::Connecting | UiEvent::Listening => {}
            UiEvent::Ended { reason, error } => { let _ = ended.send((id, reason.filter(|_| error))); }
            UiEvent::Audio { .. } => {
                talking.store(true, Relaxed);
                if !hushed.load(Relaxed) { ui(event); }
            }
            UiEvent::TurnComplete | UiEvent::Interrupted => {
                if event == UiEvent::TurnComplete { pulse.lock().unwrap().asking = false; }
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
