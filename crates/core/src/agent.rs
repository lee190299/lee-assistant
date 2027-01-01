//! Trò chuyện và làm việc với một model chỉ nhận chữ. Thay cho phiên Gemini Live khi người dùng
//! chọn model khác; nhận vào và phát ra cùng loại sự kiện nên phần còn lại không cần biết.
use crate::{
    mind::{first_json, Mind},
    session::{approve, instructions, next_id, report, Confirmations, Input, SessionConfig, Ui, UiEvent},
    tools::{Action, Toolbox},
    voice,
};
use base64::Engine;
use serde::Deserialize;
use serde_json::Value;
use std::sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc, Mutex};
use tokio::{sync::mpsc, task::JoinHandle, time::Instant};
use tokio_util::sync::CancellationToken;

/// Số lượt tối đa cho một yêu cầu, phòng khi model quẩn quanh.
const MAX_ROUNDS: usize = 24;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Reply {
    say: String,
    calls: Vec<Call>,
    /// Các lệnh này là đủ, không cần xem kết quả.
    done: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Call {
    #[serde(alias = "tool")]
    name: String,
    #[serde(alias = "arguments")]
    args: Value,
}

pub(crate) fn system(cfg: &SessionConfig, tools: &Toolbox) -> String {
    let list: String = tools.declarations().iter().map(|t| {
        let must: Vec<&str> = t["parameters"]["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let args: Vec<String> = t["parameters"]["properties"].as_object().into_iter().flatten().map(|(name, p)| {
            let kind = match p["enum"].as_array() {
                Some(e) => e.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|"),
                None => p["type"].as_str().unwrap_or("string").to_lowercase(),
            };
            let optional = if must.contains(&name.as_str()) { "" } else { ", không bắt buộc" };
            format!("\n    {name} ({kind}{optional}) {}", p["description"].as_str().unwrap_or_default())
        }).collect();
        format!("\n- {}: {}{}", t["name"].as_str().unwrap_or_default(), t["description"].as_str().unwrap_or_default(), args.concat())
    }).collect();
    format!(
        "{}\n\nCách trả lời: mỗi lượt chỉ trả về đúng MỘT đối tượng JSON, không thêm chữ nào bên ngoài:\n\
         {{\"say\":\"câu nói với người dùng\",\"calls\":[{{\"name\":\"open_app\",\"args\":{{\"name\":\"Zalo\"}}}}]}}\n\
         - Luôn viết say trước calls. Trả lời ngắn, vì người dùng đang chờ nghe.\n\
         - Cần làm việc: điền calls. App chạy các lệnh theo thứ tự rồi gửi lại kết quả cho bạn ở lượt sau.\n\
         - Nếu các lệnh trong lượt này chắc chắn làm trọn yêu cầu và không cần xem kết quả (mở app, mở trang, tìm kiếm, âm lượng, cuộn…), thêm \"done\":true và để say là câu báo rất ngắn, như \"Em mở Zalo đây\". Đọc xong là kết thúc, chỉ khi có lỗi app mới hỏi lại bạn.\n\
         - Nếu còn bước sau: để say rỗng, không có done.\n\
         - Gộp nhiều lệnh vào một lượt khi lệnh sau không cần nhìn kết quả lệnh trước. Bấm nút theo mã thì phải có mã từ kết quả mới nhất.\n\
         - Xong việc hoặc chỉ trò chuyện: điền say, để calls rỗng. say được đọc thành tiếng nên không dùng ký hiệu, đường dẫn hay danh sách.\n\
         - Mic luôn mở nên có câu không dành cho bạn: người dùng nói chuyện với người khác, lẩm bẩm, hay tiếng TV. Nếu rõ là vậy thì im lặng: để say và calls rỗng.\n\
         - Bạn chỉ có các lệnh dưới đây; không dùng công cụ nào khác của mình.\n\nCác lệnh:{list}",
        instructions(cfg, tools)
    )
}

/// Đọc lần lượt từng câu, trong lúc model viết tiếp và các lệnh vẫn chạy.
struct Mouth {
    ui: Ui,
    lines: mpsc::UnboundedSender<String>,
    started: AtomicBool,
    reader: Abort,
}

impl Mouth {
    fn open(agent: &Agent) -> Self {
        let (lines, mut rx) = mpsc::unbounded_channel::<String>();
        let (ui, voice) = (agent.ui.clone(), agent.cfg.voice.clone());
        let reader = Abort(tokio::spawn({
            let ui = ui.clone();
            async move {
                while let Some(line) = rx.recv().await {
                    let (tx, mut sounds) = mpsc::unbounded_channel::<voice::Sound>();
                    let play = async {
                        while let Some(s) = sounds.recv().await {
                            ui(UiEvent::Audio { data: base64::engine::general_purpose::STANDARD.encode(&s.pcm), rate: s.rate });
                        }
                    };
                    tokio::join!(voice.speak(&line, tx), play);
                }
            }
        }));
        Self { ui, lines, started: AtomicBool::new(false), reader }
    }

    fn say(&self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let gap = if self.started.swap(true, Relaxed) { " " } else { "" };
        (self.ui)(UiEvent::AssistantText { text: format!("{gap}{text}") });
        let _ = self.lines.send(text.into());
    }

    /// Chờ đọc hết những gì đã đưa.
    async fn finish(self) {
        let Self { lines, mut reader, .. } = self;
        drop(lines);
        let _ = (&mut reader.0).await;
    }
}

/// Câu trả lời đang viết dở.
#[derive(Default)]
struct Live {
    raw: String,
    /// Số byte của `say` đã đưa đi đọc.
    said: usize,
}

impl Live {
    fn push(&mut self, text: &str, mouth: &Mouth) {
        self.raw.push_str(text);
        let Some(say) = partial_say(&self.raw) else { return };
        while let Some(end) = say.get(self.said..).and_then(voice::first_sentence) {
            mouth.say(&say[self.said..self.said + end]);
            self.said += end;
        }
    }
}

/// Giá trị của "say" trong JSON chưa viết xong.
fn partial_say(raw: &str) -> Option<String> {
    let at = raw.find('{')?;
    let rest = raw[at + 1..].trim_start().strip_prefix("\"say\"")?.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    // Tìm dấu nháy đóng, hoặc cắt trước ký tự thoát còn dở.
    let (mut end, mut chars) = (0, rest.char_indices());
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => break,
            '\\' => {
                let Some((j, e)) = chars.next() else { break };
                let len = if e == 'u' { 5 } else { e.len_utf8() };
                if rest.len() < j + len { break; }
                if e == 'u' { chars.nth(3); }
                end = j + len;
            }
            _ => end = i + c.len_utf8(),
        }
    }
    serde_json::from_str(&format!("\"{}\"", &rest[..end])).ok()
}

struct Sight {
    ui_id: u64,
    job: JoinHandle<()>,
}

struct Agent {
    cfg: SessionConfig,
    mind: Arc<dyn Mind>,
    tools: Toolbox,
    ui: Ui,
    confirms: Arc<Confirmations>,
    system: String,
    /// Chưa có lượt nào trong cuộc trò chuyện này.
    fresh: AtomicBool,
    sight: Mutex<Option<Sight>>,
    notices: mpsc::UnboundedSender<String>,
}

/// Việc bị bỏ giữa chừng vẫn phải khép lại trên giao diện.
struct Open<'a> {
    agent: &'a Agent,
    id: u64,
    done: bool,
}
impl Drop for Open<'_> {
    fn drop(&mut self) {
        if !self.done {
            self.agent.confirms.answer(self.id, false);
            (self.agent.ui)(UiEvent::ToolFinished { id: self.id, ok: false, message: "Đã dừng theo lời bạn".into() });
        }
    }
}

struct Thinking<'a>(&'a Ui);
impl<'a> Thinking<'a> {
    fn new(ui: &'a Ui) -> Self {
        ui(UiEvent::Thinking { on: true });
        Self(ui)
    }
}
impl Drop for Thinking<'_> {
    fn drop(&mut self) {
        (self.0)(UiEvent::Thinking { on: false });
    }
}

struct Abort(JoinHandle<()>);
impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub async fn run(
    cfg: SessionConfig, mind: Arc<dyn Mind>, tools: Toolbox, ui: Ui, mut input: mpsc::Receiver<Input>,
    confirms: Arc<Confirmations>, stop: CancellationToken,
) {
    let (notices, mut news) = mpsc::unbounded_channel();
    let idle_after = cfg.idle_after;
    let system = system(&cfg, &tools);
    let agent = Arc::new(Agent {
        cfg, mind, tools, ui: ui.clone(), confirms, system, fresh: AtomicBool::new(true), sight: Mutex::default(), notices,
    });
    ui(UiEvent::Listening);
    let mut work: Option<Abort> = None;
    let mut request = String::new(); // yêu cầu gần nhất, model có thể chưa kịp ghi nhớ khi bị ngắt
    let mut last_activity = Instant::now();
    let reason = loop {
        let busy = work.as_ref().is_some_and(|w| !w.0.is_finished());
        tokio::select! {
            _ = stop.cancelled() => break None,
            item = input.recv() => {
                last_activity = Instant::now();
                match item {
                    None => break None,
                    Some(Input::Audio(_) | Input::Wake) => {} // model này chỉ nhận chữ
                    Some(Input::Cancel) => {
                        if work.take().is_some() && busy { agent.mind.cancel().await; }
                        agent.stop_sight();
                    }
                    Some(Input::Text(text)) => {
                        let mut prompt = format!("Người dùng nói: {text}");
                        if work.take().is_some() && busy {
                            agent.mind.cancel().await;
                            prompt.push_str(&format!("\n(Câu này chen ngang khi đang làm yêu cầu: “{request}”. Nếu câu này bổ sung hay sửa việc đó thì làm tiếp cho trọn, nếu là việc khác thì bỏ việc cũ.)"));
                            request = format!("{request} / {text}");
                        } else {
                            request = text;
                        }
                        work = Some(agent.start(prompt));
                    }
                }
            }
            Some(message) = news.recv(), if !busy => {
                last_activity = Instant::now();
                work = Some(agent.start(message));
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(500).min(idle_after)) => {
                let playing = agent.sight.lock().unwrap().as_ref().is_some_and(|s| !s.job.is_finished());
                if busy || playing {
                    last_activity = Instant::now();
                } else if last_activity.elapsed() >= idle_after {
                    break Some("Tạm nghỉ vì không nghe thấy gì".to_string());
                }
            }
        }
    };
    if work.take().is_some_and(|w| !w.0.is_finished()) {
        agent.mind.cancel().await;
    }
    agent.stop_sight();
    ui(UiEvent::Ended { reason, error: false });
}

impl Agent {
    fn start(self: &Arc<Self>, prompt: String) -> Abort {
        let me = self.clone();
        Abort(tokio::spawn(async move {
            if let Err(text) = me.converse(prompt).await {
                (me.ui)(UiEvent::Notice { text, error: true });
                (me.ui)(UiEvent::TurnComplete);
            }
        }))
    }

    async fn converse(self: &Arc<Self>, mut prompt: String) -> Res {
        let mut retried = false;
        let mouth = Mouth::open(self);
        for _ in 0..MAX_ROUNDS {
            let live = Mutex::new(Live::default());
            let raw = {
                let _thinking = Thinking::new(&self.ui);
                let on_text = |text: &str| live.lock().unwrap().push(text, &mouth);
                self.mind.turn_live(&self.system, &prompt, self.fresh.load(Relaxed), &on_text).await?
            };
            self.fresh.store(false, Relaxed);
            let reply = match first_json::<Reply>(&raw) {
                Some(r) => r,
                None if raw.contains('{') && !retried => {
                    retried = true;
                    prompt = "Câu trả lời vừa rồi không phải JSON hợp lệ. Hãy gửi lại đúng một đối tượng JSON.".into();
                    continue;
                }
                None if raw.contains('{') => return Err("Model trả lời không đúng dạng. Hãy thử model khác.".into()),
                None => Reply { say: raw, ..Default::default() }, // model quên khung, nhưng vẫn là lời đáp
            };
            // Phần chưa kịp đọc lúc model đang viết.
            let said = live.into_inner().unwrap().said;
            mouth.say(reply.say.get(said..).unwrap_or_default());
            let mut results = String::from("Kết quả các lệnh:");
            let mut failed = false;
            for call in &reply.calls {
                let (ok, message) = self.call(call).await;
                results.push_str(&format!("\n[{}] {}: {message}", if ok { "ok" } else { "LỖI" }, call.name));
                if !ok {
                    results.push_str("\nCác lệnh sau lệnh này chưa chạy.");
                    failed = true;
                    break;
                }
            }
            if reply.calls.is_empty() || (reply.done && !failed) {
                mouth.finish().await;
                (self.ui)(UiEvent::TurnComplete);
                return Ok(());
            }
            prompt = results;
        }
        Err("Đã làm quá nhiều bước mà chưa xong nên dừng lại. Hãy chia nhỏ yêu cầu.".into())
    }

    async fn call(self: &Arc<Self>, call: &Call) -> (bool, String) {
        if call.name == "stop_by_sight" {
            return (true, if self.stop_sight() { "Đã dừng" } else { "Không có việc nào đang chạy" }.into());
        }
        let args = if call.args.is_object() { call.args.clone() } else { serde_json::json!({}) };
        let mut open = Open { agent: self, id: next_id(), done: false };
        let id = open.id;
        let action = approve(&self.tools, &self.ui, &self.confirms, self.cfg.confirm_within, id, &call.name, &args).await;
        let outcome = match action {
            Err(why) => Err(why),
            Ok(action @ Action::BySight { .. }) => {
                open.done = true;
                self.play(id, action);
                return (true, "Đã bắt đầu, đang chạy nền. App sẽ báo khi xong. Nói ngắn gọn là đã bắt đầu".into());
            }
            Ok(action) => self.tools.perform(&action).await,
        };
        open.done = true;
        report(&self.ui, id, outcome)
    }

    fn play(self: &Arc<Self>, id: u64, action: Action) {
        let (tools, ui, notices) = (self.tools.clone(), self.ui.clone(), self.notices.clone());
        let job = tokio::spawn(async move {
            let show = ui.clone();
            let result = tools.by_sight(&action, &move |message| show(UiEvent::ToolProgress { id, message })).await;
            let (_, message) = report(&ui, id, result);
            let _ = notices.send(format!("Việc tự điều khiển đã kết thúc: {message}. Báo cho người dùng một câu."));
        });
        *self.sight.lock().unwrap() = Some(Sight { ui_id: id, job });
    }

    fn stop_sight(&self) -> bool {
        let Some(s) = self.sight.lock().unwrap().take().filter(|s| !s.job.is_finished()) else { return false };
        s.job.abort();
        (self.ui)(UiEvent::ToolFinished { id: s.ui_id, ok: false, message: "Đã dừng theo lời bạn".into() });
        true
    }
}

type Res = Result<(), String>;

#[cfg(test)]
mod tests {
    use super::partial_say;

    #[test]
    fn reads_a_reply_while_it_is_being_written() {
        let whole = r#"{"say":"Dạ \"được\" ạ.\nXong \u00e0","calls":[]}"#;
        assert_eq!(partial_say(whole).as_deref(), Some("Dạ \"được\" ạ.\nXong à"));
        // Cắt ở đâu cũng không hỏng, và chỉ dài thêm chứ không đổi.
        let mut before = String::new();
        for (i, _) in whole.char_indices() {
            if let Some(now) = partial_say(&whole[..i]) {
                assert!(now.starts_with(&before), "{now:?} {before:?}");
                before = now;
            }
        }
        assert_eq!(partial_say(r#"{"calls":[]"#), None);
    }
}
