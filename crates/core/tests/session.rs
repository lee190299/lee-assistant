//! Chạy phiên thật với một máy chủ Gemini giả qua WebSocket và một máy tính giả.
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use oi_core::{apps::App, platform::*, screen::*, session::*, sight::{Brain, BrainError, Move, Step}, tools::Toolbox};
use serde_json::{json, Value};
use std::{sync::{Arc, Mutex}, time::Duration};
use tokio::{net::{TcpListener, TcpStream}, sync::mpsc, time::timeout};
use tokio_tungstenite::{accept_async, tungstenite::Message, WebSocketStream};
use tokio_util::sync::CancellationToken;
use url::Url;

#[derive(Default)]
struct FakeMac { log: Mutex<Vec<String>>, level: Mutex<u8> }
fn app(n: &str) -> App { App { name: n.into(), path: format!("/Applications/{n}.app").into() } }

#[async_trait]
impl Platform for FakeMac {
    fn name(&self) -> &'static str { "macOS" }
    fn supports(&self, _: Capability) -> bool { true }
    async fn installed_apps(&self) -> Res<Vec<App>> { Ok(vec![app("Zalo"), app("Notes")]) }
    async fn running_apps(&self) -> Res<Vec<App>> {
        Ok(vec![App { name: "Ghi chú".into(), path: "/System/Applications/Notes.app".into() }])
    }
    async fn open_app(&self, a: &App) -> Res<()> { self.log.lock().unwrap().push(format!("open {}", a.name)); Ok(()) }
    async fn quit_app(&self, a: &App) -> Res<bool> { self.log.lock().unwrap().push(format!("quit {}", a.name)); Ok(true) }
    async fn open_url(&self, u: &Url) -> Res<()> { self.log.lock().unwrap().push(format!("url {u}")); Ok(()) }
    async fn volume(&self) -> Res<Volume> { Ok(Volume { level: *self.level.lock().unwrap(), muted: false }) }
    async fn set_volume(&self, l: u8) -> Res<()> { *self.level.lock().unwrap() = l; Ok(()) }
    async fn set_muted(&self, _: bool) -> Res<()> { Ok(()) }
}

/// Một cửa sổ Zalo giả. Bấm "e1" (Mẹ) thì ô nhập tin hiện ra.
struct FakeScreen { log: Mutex<Vec<String>>, front: Mutex<(isize, String)>, chat_open: Mutex<bool> }
impl Default for FakeScreen {
    fn default() -> Self { Self { log: Mutex::default(), front: Mutex::new((7, "Zalo".into())), chat_open: Mutex::default() } }
}
impl FakeScreen {
    fn say(&self, s: String) { self.log.lock().unwrap().push(s); }
    fn log(&self) -> Vec<String> { self.log.lock().unwrap().clone() }
}
fn ui(id: &str, role: &str, name: &str) -> UiNode {
    UiNode { id: id.into(), role: role.into(), name: name.into(), is_enabled: true,
        rect: Rect { left: 0, top: 0, right: 90, bottom: 30 }, ..Default::default() }
}
#[async_trait]
impl Screen for FakeScreen {
    fn has_access(&self) -> bool { true }
    fn request_access(&self) {}
    async fn front(&self) -> Res<WindowInfo> {
        let (hwnd, process_name) = self.front.lock().unwrap().clone();
        Ok(WindowInfo { hwnd, process_name, is_foreground: true, rect: Rect { left: 0, top: 0, right: 1000, bottom: 1000 }, ..Default::default() })
    }
    async fn snapshot(&self, _: isize) -> Res<UiSnapshot> {
        let mut nodes = vec![ui("e1", "item", "Mẹ"), ui("e2", "btn", "Xoá trò chuyện"), ui("e3", "edit", "Mật khẩu")];
        nodes[2].is_protected = true;
        if *self.chat_open.lock().unwrap() { nodes.push(ui("e4", "edit", "Nhập @, tin nhắn tới Mẹ")); nodes.push(ui("e5", "btn", "Gửi")); }
        Ok(UiSnapshot { window: self.front().await?, nodes, ..Default::default() })
    }
    // Như máy Mac thật: chữ nằm ở phần tử con nên phép kiểm tra nhanh thấy nhãn rỗng.
    async fn verify(&self, n: &UiNode) -> Res<TargetVerification> {
        Ok(if n.role == "item" { TargetVerification::StaleTarget { reason: "label changed to ''".into() } }
            else { TargetVerification::Matched { center: n.center() } })
    }
    async fn press(&self, _: isize, n: &UiNode, _: bool) -> Res<()> {
        self.say(format!("press {}", n.name)); *self.chat_open.lock().unwrap() = true; Ok(())
    }
    async fn focus(&self, _: isize, n: &UiNode) -> Res<()> { self.say(format!("focus {}", n.id)); Ok(()) }
    async fn focused(&self) -> Res<Option<UiNode>> { Ok(None) }
    async fn insert_text(&self, _: isize, t: &str, _: bool) -> Res<()> { self.say(format!("type {t}")); Ok(()) }
    async fn keys(&self, _: isize, k: &str) -> Res<()> { self.say(format!("keys {k}")); Ok(()) }
    async fn scroll(&self, _: isize, _: (i32, i32), d: &str, _: i32, t: Duration, _: bool) -> Res<()> {
        self.say(format!("scroll {d}")); tokio::time::sleep(t).await; self.say("scrolled".into()); Ok(())
    }
    fn has_sight(&self) -> bool { true }
    fn request_sight(&self) {}
    async fn capture(&self, _: Rect) -> Res<String> { Ok(self.log().len().to_string()) }
    async fn hold(&self, _: isize, k: &str, _: Duration) -> Res<()> { self.say(format!("hold {k}")); tokio::time::sleep(Duration::from_millis(20)).await; Ok(()) }
    async fn click_at(&self, _: isize, at: (i32, i32), _: bool) -> Res<()> { self.say(format!("click {at:?}")); Ok(()) }
    async fn drag(&self, _: isize, _: (i32, i32), _: (i32, i32)) -> Res<()> { Ok(()) }
    fn compact(&self, on: bool) { self.say(format!("compact {on}")); }
    async fn switch_tab(&self, _: isize, _: &str) -> Res<Option<String>> { Ok(None) }
}

/// Đi phải mãi. Nếu được bảo "mua" thì bấm nút mua.
struct Player;
#[async_trait]
impl Brain for Player {
    async fn next(&self, task: &str, _: &str) -> Result<Move, BrainError> {
        let step = |action: &str, key: &str, label: &str| Step { action: action.into(), key: key.into(), label: label.into(), x: 900, y: 900, ..Default::default() };
        let steps = if task.contains("Mục tiêu: mua") { vec![step("click", "", "Mua ngay")] } else { vec![step("key", "right", "")] };
        Ok(Move { thought: "Đi phải".into(), status: "continue".into(), steps })
    }
}

struct Rig {
    screen: Arc<FakeScreen>,
    mac: Arc<FakeMac>, listener: TcpListener, events: mpsc::UnboundedReceiver<UiEvent>,
    input: mpsc::Sender<Input>, confirms: Arc<Confirmations>, stop: CancellationToken,
}
type Server = WebSocketStream<TcpStream>;

async fn rig(idle_ms: u64, confirm_ms: u64) -> Rig {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mac = Arc::new(FakeMac::default());
    let screen = Arc::new(FakeScreen::default());
    let (etx, events) = mpsc::unbounded_channel();
    let (input, irx) = mpsc::channel(64);
    let confirms = Arc::new(Confirmations::default());
    let stop = CancellationToken::new();
    let cfg = SessionConfig {
        endpoint: format!("ws://{}/live", listener.local_addr().unwrap()), api_key: "k".into(),
        model: "test".into(), now: || "nay".into(), wake: None,
        idle_after: Duration::from_millis(idle_ms), confirm_within: Duration::from_millis(confirm_ms), heard_locally: false, mind: None, voice: Arc::new(oi_core::voice::Silent),
    };
    tokio::spawn(run(cfg, Toolbox::new(mac.clone(), screen.clone()).with_brain(Arc::new(Player)), Arc::new(move |e| { let _ = etx.send(e); }), irx, confirms.clone(), stop.clone()));
    Rig { screen, mac, listener, events, input, confirms, stop }
}
impl Rig {
    async fn accept(&self) -> (Server, Value) {
        let (tcp, _) = self.listener.accept().await.unwrap();
        let mut ws = accept_async(tcp).await.unwrap();
        let setup = recv(&mut ws).await;
        push(&mut ws, json!({"setupComplete": {}})).await;
        (ws, setup)
    }
    async fn until(&mut self, f: impl Fn(&UiEvent) -> bool) -> UiEvent {
        timeout(Duration::from_secs(5), async {
            loop { let e = self.events.recv().await.unwrap(); if f(&e) { return e; } }
        }).await.expect("không thấy sự kiện")
    }
    fn log(&self) -> Vec<String> { self.mac.log.lock().unwrap().clone() }
}
async fn push(ws: &mut Server, v: Value) { ws.send(Message::binary(v.to_string().into_bytes())).await.unwrap(); }
async fn recv(ws: &mut Server) -> Value {
    let m = timeout(Duration::from_secs(5), ws.next()).await.unwrap().unwrap().unwrap();
    serde_json::from_str(m.to_text().unwrap()).unwrap()
}
async fn call(ws: &mut Server, id: &str, name: &str, args: Value) {
    push(ws, json!({"toolCall": {"functionCalls": [{"id": id, "name": name, "args": args}]}})).await;
}
fn response(v: &Value) -> &Value { &v["toolResponse"]["functionResponses"][0] }

#[tokio::test]
async fn opens_an_app_and_reports_back() {
    let mut r = rig(5000, 1000).await;
    r.input.send(Input::Audio("AAAA".into())).await.unwrap(); // nói trước khi kết nối xong
    let (mut ws, setup) = r.accept().await;
    assert_eq!(setup["setup"]["generationConfig"]["responseModalities"][0], "AUDIO");
    assert_eq!(setup["setup"]["tools"][0]["functionDeclarations"].as_array().unwrap().len(), 16);
    assert_eq!(recv(&mut ws).await["realtimeInput"]["audio"]["data"], "AAAA");
    call(&mut ws, "c1", "open_app", json!({"name": "da lo"})).await;
    assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], false);
    call(&mut ws, "c2", "open_app", json!({"name": "zalo"})).await;
    let reply = recv(&mut ws).await;
    assert_eq!(response(&reply)["id"], "c2");
    assert_eq!(response(&reply)["response"]["ok"], true);
    assert_eq!(r.log(), ["open Zalo"]);
    push(&mut ws, json!({"serverContent": {"interrupted": true, "modelTurn": {"parts": [{"inlineData": {"data": "BBBB"}}]}}})).await;
    r.until(|e| *e == UiEvent::Interrupted).await;
    r.until(|e| matches!(e, UiEvent::Audio { .. })).await;
    r.stop.cancel();
    assert_eq!(r.until(|e| matches!(e, UiEvent::Ended { .. })).await, UiEvent::Ended { reason: None, error: false });
}

#[tokio::test]
async fn quitting_waits_for_a_click() {
    let mut r = rig(5000, 5000).await;
    let (mut ws, _) = r.accept().await;
    for (allow, id) in [(false, "a"), (true, "b")] {
        call(&mut ws, id, "quit_app", json!({"name": "Notes"})).await;
        let UiEvent::Confirm { id: ask, label } = r.until(|e| matches!(e, UiEvent::Confirm { .. })).await else { unreachable!() };
        assert_eq!(label, "Thoát Notes");
        assert!(r.log().is_empty());
        r.confirms.answer(ask, allow);
        assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], allow);
    }
    assert_eq!(r.log(), ["quit Notes"]);
}

#[tokio::test]
async fn silence_and_stop_both_mean_no() {
    let r = rig(5000, 50).await;
    let (mut ws, _) = r.accept().await;
    call(&mut ws, "a", "quit_app", json!({"name": "ghi chú"})).await;
    assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], false);
    assert!(r.log().is_empty());

    let mut r = rig(5000, 5000).await;
    let (mut ws, _) = r.accept().await;
    call(&mut ws, "a", "quit_app", json!({"name": "ghi chú"})).await;
    let UiEvent::Confirm { id, .. } = r.until(|e| matches!(e, UiEvent::Confirm { .. })).await else { unreachable!() };
    r.stop.cancel();
    r.until(|e| matches!(e, UiEvent::Ended { .. })).await;
    r.confirms.answer(id, true); // bấm muộn sau khi đã dừng
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(r.log().is_empty());
}

#[tokio::test]
async fn resumes_after_go_away_and_sleeps_when_idle() {
    let mut r = rig(200, 1000).await;
    let (mut ws, _) = r.accept().await;
    push(&mut ws, json!({"sessionResumptionUpdate": {"newHandle": "h1", "resumable": true}})).await;
    push(&mut ws, json!({"goAway": {"timeLeft": "5s"}})).await;
    let (_ws, setup) = r.accept().await;
    assert_eq!(setup["setup"]["sessionResumption"]["handle"], "h1");
    let end = r.until(|e| matches!(e, UiEvent::Ended { .. })).await;
    assert!(matches!(end, UiEvent::Ended { reason: Some(_), error: false }));
}

#[tokio::test]
async fn tools_are_bounded() {
    let mac = Arc::new(FakeMac::default());
    let t = Toolbox::new(mac.clone(), Arc::new(FakeScreen::default()));
    for bad in ["file:///etc/passwd", "javascript://x", "ssh://a"] {
        assert!(t.plan("open_url", &json!({"url": bad})).await.is_err(), "{bad}");
    }
    assert!(t.plan("rm", &json!({})).await.is_err());
    *mac.level.lock().unwrap() = 95;
    let a = t.plan("set_volume", &json!({"change": 20})).await.unwrap();
    assert_eq!(t.perform(&a.action).await.unwrap(), "Âm lượng hiện là 100%");
    for (site, q) in [("youtube", "search_query=nh"), ("maps", "api=1&query=nh")] {
        let a = t.plan("search_web", &json!({"query": "nhạc & thơ", "site": site})).await.unwrap();
        t.perform(&a.action).await.unwrap();
        let last = mac.log.lock().unwrap().last().unwrap().clone();
        assert!(last.contains(q) && last.contains("%26"), "{last}");
    }
}

fn message(v: &Value) -> &str { response(v)["response"]["message"].as_str().unwrap() }

#[tokio::test]
async fn sends_a_message_only_after_showing_it() {
    let mut r = rig(9000, 5000).await;
    let (mut ws, _) = r.accept().await;
    // Hai lệnh trong một lượt phải chạy đúng thứ tự.
    push(&mut ws, json!({"toolCall": {"functionCalls": [
        {"id": "1", "name": "read_screen", "args": {}},
        {"id": "2", "name": "click", "args": {"id": "e1", "name": "Mẹ"}}]}})).await;
    assert!(message(&recv(&mut ws).await).contains("e1 item \"Mẹ\""));
    assert!(message(&recv(&mut ws).await).contains("e4 edit"));

    for (allow, id) in [(false, "3"), (true, "4")] {
        call(&mut ws, id, "type_text", json!({"id": "e4", "text": "Tối nay con về", "press_enter": true})).await;
        let UiEvent::Confirm { id: ask, label } = r.until(|e| matches!(e, UiEvent::Confirm { .. })).await else { unreachable!() };
        assert_eq!(label, "Nhập “Tối nay con về” rồi nhấn Enter trong Zalo");
        assert_eq!(r.screen.log(), ["press Mẹ"]);
        r.confirms.answer(ask, allow);
        assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], allow);
    }
    assert_eq!(r.screen.log(), ["press Mẹ", "focus e4", "type Tối nay con về", "keys enter"]);
}

#[tokio::test]
async fn refuses_guesses_passwords_and_moved_windows() {
    let mut r = rig(9000, 5000).await;
    let (mut ws, _) = r.accept().await;
    let mut n = 0;
    let mut refused = |name: &'static str, args: Value| { n += 1; (n.to_string(), name, args) };
    let before = refused("click", json!({"id": "e1", "name": "Mẹ"})); // chưa đọc màn hình
    call(&mut ws, &before.0, before.1, before.2).await;
    assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], false);
    call(&mut ws, "look", "read_screen", json!({})).await;
    recv(&mut ws).await;
    for (id, name, args) in [
        refused("click", json!({"id": "e9", "name": "Mẹ"})),
        refused("click", json!({"id": "e1", "name": "Bố"})),
        refused("type_text", json!({"id": "e3", "text": "x"})),
        refused("wait_for", json!({"text": "không có", "seconds": 1})),
    ] {
        call(&mut ws, &id, name, args).await;
        assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], false);
    }
    // Duyệt xong nhưng người dùng đã chuyển cửa sổ: không bấm.
    call(&mut ws, "del", "click", json!({"id": "e2", "name": "Xoá trò chuyện"})).await;
    let UiEvent::Confirm { id, label } = r.until(|e| matches!(e, UiEvent::Confirm { .. })).await else { unreachable!() };
    assert_eq!(label, "Bấm “Xoá trò chuyện” trong Zalo");
    *r.screen.front.lock().unwrap() = (8, "Notes".into());
    r.confirms.answer(id, true);
    assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], false);
    *r.screen.front.lock().unwrap() = (9, "1Password".into());
    call(&mut ws, "pw", "read_screen", json!({})).await;
    assert!(message(&recv(&mut ws).await).contains("mật khẩu"));
    assert!(r.screen.log().is_empty());
}

#[tokio::test]
async fn saying_stop_cancels_without_the_model() {
    let mut r = rig(9000, 5000).await;
    let (mut ws, _) = r.accept().await;
    push(&mut ws, json!({"toolCall": {"functionCalls": [
        {"id": "1", "name": "quit_app", "args": {"name": "ghi chú"}},
        {"id": "2", "name": "press_keys", "args": {"keys": "escape"}}]}})).await;
    r.until(|e| matches!(e, UiEvent::Confirm { .. })).await;
    push(&mut ws, json!({"serverContent": {"inputTranscription": {"text": "Dừng"}}})).await;
    push(&mut ws, json!({"serverContent": {"inputTranscription": {"text": " lại!"}}})).await;
    for _ in 0..2 {
        let reply = recv(&mut ws).await;
        assert_eq!(response(&reply)["response"]["ok"], false);
        assert_ne!(response(&reply)["name"], "stopped");
    }
    assert!(r.log().is_empty() && r.screen.log().is_empty());
    // Sau khi dừng vẫn làm việc mới được, và "dừng nhạc" không phải lệnh dừng.
    push(&mut ws, json!({"serverContent": {"turnComplete": true}})).await;
    call(&mut ws, "3", "press_keys", json!({"keys": "escape"})).await;
    push(&mut ws, json!({"serverContent": {"inputTranscription": {"text": "dừng nhạc lại"}}})).await;
    assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], true);
}

#[tokio::test]
async fn plays_in_the_background_until_told_to_stop() {
    let mut r = rig(9000, 5000).await;
    let (mut ws, _) = r.accept().await;
    call(&mut ws, "g", "work_by_sight", json!({"goal": "đi phải", "minutes": 2})).await;
    let UiEvent::Confirm { id, label } = r.until(|e| matches!(e, UiEvent::Confirm { .. })).await else { unreachable!() };
    assert!(label.contains("tối đa 2 phút") && r.screen.log().is_empty());
    r.confirms.answer(id, true);
    assert_eq!(response(&recv(&mut ws).await)["response"]["running"], true);
    r.until(|e| matches!(e, UiEvent::ToolProgress { .. })).await;
    // Vẫn chỉnh được âm lượng, nhưng không được giành chuột phím.
    call(&mut ws, "v", "set_volume", json!({"level": 20})).await;
    assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], true);
    call(&mut ws, "c", "read_screen", json!({})).await;
    assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], false);
    push(&mut ws, json!({"serverContent": {"inputTranscription": {"text": "dừng chơi"}}})).await;
    r.until(|e| matches!(e, UiEvent::ToolFinished { ok: false, message, .. } if message.contains("theo lời bạn"))).await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    let log = r.screen.log();
    assert!(log.iter().filter(|l| *l == "hold right").count() >= 1 && log.last().unwrap() == "compact false", "{log:?}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(r.screen.log().len(), log.len());
    call(&mut ws, "again", "read_screen", json!({})).await;
    assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], true);
}

#[tokio::test]
async fn never_buys_while_playing() {
    let mut r = rig(9000, 5000).await;
    let (mut ws, _) = r.accept().await;
    call(&mut ws, "g", "work_by_sight", json!({"goal": "mua vật phẩm"})).await;
    let UiEvent::Confirm { id, .. } = r.until(|e| matches!(e, UiEvent::Confirm { .. })).await else { unreachable!() };
    r.confirms.answer(id, true);
    recv(&mut ws).await;
    let notice = recv(&mut ws).await;
    assert!(notice["realtimeInput"]["text"].as_str().unwrap().contains("Mua ngay"), "{notice}");
    assert!(!r.screen.log().iter().any(|l| l.starts_with("click")));
}

#[tokio::test]
async fn a_long_scroll_stops_midway() {
    let mut r = rig(9000, 5000).await;
    let (mut ws, _) = r.accept().await;
    call(&mut ws, "s", "scroll", json!({"direction": "down", "seconds": 60})).await;
    r.until(|e| matches!(e, UiEvent::ToolStarted { .. })).await;
    push(&mut ws, json!({"serverContent": {"inputTranscription": {"text": "dừng lại"}}})).await;
    assert_eq!(response(&recv(&mut ws).await)["response"]["ok"], false);
    assert_eq!(r.screen.log(), ["scroll down"]);
}

// ---- Nghe trên máy ----
use oi_core::{home::Home, session::Wake};
use oi_core::{ears::{Ear, Heard}, local, mind::Mind};
type Voice = mpsc::UnboundedSender<Heard>;

/// Như `rig`, nhưng câu nói tới từ một "tai" giả. `key` rỗng là chưa có API key.
async fn local_rig(key: &str, idle_ms: u64) -> (Rig, Voice) { local_rig_with(key, idle_ms, None).await }
async fn local_rig_with(key: &str, idle_ms: u64, mind: Option<Arc<dyn Mind>>) -> (Rig, Voice) { wake_rig(key, idle_ms, mind, None).await }
async fn wake_rig(key: &str, idle_ms: u64, mind: Option<Arc<dyn Mind>>, wake: Option<Wake>) -> (Rig, Voice) { home_rig(key, idle_ms, mind, wake, None).await }
async fn home_rig(key: &str, idle_ms: u64, mind: Option<Arc<dyn Mind>>, wake: Option<Wake>, home: Option<Arc<Home>>) -> (Rig, Voice) {
    let mut r = rig(5000, 1000).await;
    r.stop.cancel(); // bỏ phiên đám mây mà `rig` mở sẵn
    r.until(|e| matches!(e, UiEvent::Ended { .. })).await;
    r.listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (etx, events) = mpsc::unbounded_channel();
    let (input, irx) = mpsc::channel(64);
    let (voice, heard) = mpsc::unbounded_channel();
    let (audio, kept) = std::sync::mpsc::channel();
    std::mem::forget(kept);
    (r.events, r.input, r.stop) = (events, input, CancellationToken::new());
    let cfg = SessionConfig {
        endpoint: format!("ws://{}/live", r.listener.local_addr().unwrap()), api_key: key.into(), model: "test".into(), now: || "nay".into(), wake,
        idle_after: Duration::from_millis(idle_ms), confirm_within: Duration::from_millis(1000), heard_locally: true, mind, voice: Arc::new(Beeper),
    };
    let tools = Toolbox::new(r.mac.clone(), r.screen.clone()).with_brain(Arc::new(Player)).with_home(home);
    tokio::spawn(local::run(cfg, tools, Arc::new(move |e| { let _ = etx.send(e); }), irx, r.confirms.clone(), r.stop.clone(),
        Ear { audio, heard }, vec![app("Zalo"), app("Notes")]));
    r.until(|e| matches!(e, UiEvent::Listening | UiEvent::Standby)).await;
    (r, voice)
}
fn done(e: &UiEvent) -> bool { matches!(e, UiEvent::ToolFinished { .. }) }

#[tokio::test]
async fn short_commands_need_no_cloud_and_run_once() {
    let (mut r, voice) = local_rig("", 5000).await;
    voice.send(Heard::Partial("Mở".into())).unwrap();
    voice.send(Heard::Partial("Mở Zalo".into())).unwrap();
    r.until(done).await; // làm trước cả khi câu được chốt
    assert_eq!(r.log(), ["open Zalo"]);
    voice.send(Heard::Final("Mở Zalo.".into())).unwrap();
    voice.send(Heard::Final("Âm lượng ba mươi".into())).unwrap();
    r.until(done).await;
    assert_eq!((r.log(), *r.mac.level.lock().unwrap()), (vec!["open Zalo".to_string()], 30));
    // Câu khó mà chưa có key thì nói rõ, không im lặng.
    voice.send(Heard::Final("Mai trời có mưa không?".into())).unwrap();
    let UiEvent::Notice { text, .. } = r.until(|e| matches!(e, UiEvent::Notice { .. })).await else { unreachable!() };
    assert!(text.contains("Mai trời có mưa không?") && text.contains("API key"));
}

#[tokio::test]
async fn quitting_by_voice_still_waits_for_a_click() {
    let (mut r, voice) = local_rig("", 5000).await;
    voice.send(Heard::Final("Tắt ghi chú đi".into())).unwrap();
    let UiEvent::Confirm { id, .. } = r.until(|e| matches!(e, UiEvent::Confirm { .. })).await else { unreachable!() };
    assert!(r.log().is_empty());
    r.confirms.answer(id, true);
    r.until(done).await;
    assert_eq!(r.log(), ["quit Notes"]);
}

#[tokio::test]
async fn hard_sentences_reach_gemini_as_text_and_can_be_cut_short() {
    let (mut r, voice) = local_rig("k", 5000).await;
    voice.send(Heard::Partial("Mở Zalo".into())).unwrap();
    r.until(done).await;
    voice.send(Heard::Final("Mở Zalo rồi nhắn mẹ tối con về".into())).unwrap();
    let (mut ws, _) = r.accept().await;
    let said = recv(&mut ws).await["realtimeInput"]["text"].as_str().unwrap().to_string();
    assert!(said.starts_with("Mở Zalo rồi nhắn mẹ tối con về") && said.contains("Máy đã tự làm phần: “Mở Zalo”"), "{said}");

    let audio = |d: &str| json!({"serverContent": {"modelTurn": {"parts": [{"inlineData": {"data": d}}]}}});
    push(&mut ws, audio("AAAA")).await;
    r.until(|e| *e == UiEvent::Audio { data: "AAAA".into(), rate: 24_000 }).await;
    voice.send(Heard::Partial("Khoan đã".into())).unwrap();
    r.until(|e| *e == UiEvent::Interrupted).await;
    push(&mut ws, audio("BBBB")).await; // phần còn lại của lượt bị ngắt phải bỏ
    push(&mut ws, json!({"serverContent": {"turnComplete": true}})).await;
    push(&mut ws, audio("CCCC")).await;
    let next = r.until(|e| matches!(e, UiEvent::Audio { .. })).await;
    assert_eq!(next, UiEvent::Audio { data: "CCCC".into(), rate: 24_000 });
}

#[tokio::test]
async fn saying_stop_halts_a_local_scroll() {
    let (mut r, voice) = local_rig("", 5000).await;
    voice.send(Heard::Final("Cuộn từ từ cho tôi đọc".into())).unwrap();
    r.until(|e| matches!(e, UiEvent::ToolStarted { .. })).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    voice.send(Heard::Partial("Dừng lại".into())).unwrap();
    assert!(matches!(r.until(done).await, UiEvent::ToolFinished { ok: false, .. }));
    assert!(!r.screen.log().contains(&"scrolled".to_string()));
}

#[tokio::test]
async fn silence_ends_local_listening() {
    let (mut r, _voice) = local_rig("k", 150).await;
    let UiEvent::Ended { reason: Some(_), error: false } = r.until(|e| matches!(e, UiEvent::Ended { .. })).await else { panic!() };
}

// ---- Model khác Gemini ----
/// Mỗi câu một mẩu tiếng, nội dung là chính câu đó.
struct Beeper;
#[async_trait]
impl oi_core::voice::Voice for Beeper {
    async fn speak(&self, text: &str, out: mpsc::UnboundedSender<oi_core::voice::Sound>) {
        let _ = out.send(oi_core::voice::Sound { pcm: text.into(), rate: 48_000 });
    }
}
/// Viết từng chữ một, và chỉ viết nốt khi được phép.
struct SlowWriter { go_on: tokio::sync::Notify }
#[async_trait]
impl Mind for SlowWriter {
    async fn turn(&self, _: &str, _: &str, _: Option<&str>, _: bool) -> Result<String, String> { unreachable!() }
    async fn turn_live(&self, _: &str, _: &str, _: bool, on_text: &(dyn Fn(&str) + Send + Sync)) -> Result<String, String> {
        let (first, rest) = (r#"{"say":"Em mở đây. Chờ"#, r#" chút nhé","calls":[{"name":"open_app","args":{"name":"Zalo"}}],"done":true}"#);
        first.chars().for_each(|c| on_text(&c.to_string()));
        self.go_on.notified().await;
        on_text(rest);
        Ok(format!("{first}{rest}"))
    }
}

#[tokio::test]
async fn speaks_before_the_model_finishes_and_skips_the_last_round() {
    use base64::Engine;
    let sound = |t: &str| UiEvent::Audio { data: base64::engine::general_purpose::STANDARD.encode(t), rate: 48_000 };
    let mind = Arc::new(SlowWriter { go_on: Default::default() });
    let (mut r, voice) = local_rig_with("", 5000, Some(mind.clone())).await;
    voice.send(Heard::Final("Mở ứng dụng nhắn tin giúp anh với em ơi".into())).unwrap();
    r.until(|e| *e == sound("Em mở đây.")).await; // model vẫn đang viết dở
    mind.go_on.notify_one();
    r.until(|e| *e == sound("Chờ chút nhé")).await;
    r.until(|e| *e == UiEvent::TurnComplete).await; // không hỏi model thêm lượt nào
    assert_eq!(r.log(), ["open Zalo"]);
}

/// Trả lần lượt các câu soạn sẵn và ghi lại những gì được hỏi.
#[derive(Default)]
struct Script { replies: Mutex<Vec<&'static str>>, asked: Mutex<Vec<String>>, slow: Mutex<bool> }
#[async_trait]
impl Mind for Script {
    async fn turn(&self, system: &str, prompt: &str, _: Option<&str>, fresh: bool) -> Result<String, String> {
        assert!(system.contains("open_app") && system.contains("\"calls\""));
        let slow = { let mut asked = self.asked.lock().unwrap(); asked.push(format!("{fresh} {prompt}")); *self.slow.lock().unwrap() && asked.len() == 1 };
        if slow { tokio::time::sleep(Duration::from_secs(30)).await; }
        Ok(self.replies.lock().unwrap().remove(0).into())
    }
}

#[tokio::test]
async fn another_model_works_step_by_step() {
    let mind = Arc::new(Script { replies: Mutex::new(vec![
        "```json\n{\"say\":\"\",\"calls\":[{\"name\":\"open_app\",\"args\":{\"name\":\"Zalo\"}},{\"name\":\"open_app\",\"args\":{\"name\":\"Photoshop\"}},{\"name\":\"open_app\",\"args\":{\"name\":\"Notes\"}}]}\n```",
        "{\"calls\": [", // hỏng, phải được nhắc
        r#"{"calls":[{"name":"quit_app","args":{"name":"Notes"}}]}"#,
        r#"{"say":"Em mở Zalo rồi"}"#,
    ]), ..Default::default() });
    let (mut r, voice) = local_rig_with("", 5000, Some(mind.clone())).await;
    voice.send(Heard::Final("Mở Zalo rồi mở Photoshop và ghi chú".into())).unwrap();
    // Việc thoát app vẫn phải hỏi, dù model nào ra lệnh.
    let UiEvent::Confirm { id, .. } = r.until(|e| matches!(e, UiEvent::Confirm { .. })).await else { unreachable!() };
    r.confirms.answer(id, false);
    assert_eq!(r.until(|e| matches!(e, UiEvent::AssistantText { .. })).await, UiEvent::AssistantText { text: "Em mở Zalo rồi".into() });
    assert_eq!(r.log(), ["open Zalo"]);
    let asked = mind.asked.lock().unwrap().clone();
    assert!(asked[0].starts_with("true Người dùng nói: Mở Zalo rồi"), "{asked:?}");
    assert!(asked[1].contains("[ok] open_app") && asked[1].contains("[LỖI] open_app") && asked[1].contains("chưa chạy"), "{asked:?}");
    assert!(asked[2].contains("JSON") && asked[3].contains("không đồng ý") && asked[3].starts_with("false"), "{asked:?}");
}

#[tokio::test]
async fn a_new_sentence_steers_a_slow_model() {
    let mind = Arc::new(Script { replies: Mutex::new(vec![r#"{"say":"Dạ"}"#]), slow: Mutex::new(true), ..Default::default() });
    let (mut r, voice) = local_rig_with("", 5000, Some(mind.clone())).await;
    voice.send(Heard::Final("Tìm vé tàu đi Nha Trang".into())).unwrap();
    while mind.asked.lock().unwrap().is_empty() { tokio::time::sleep(Duration::from_millis(10)).await; }
    voice.send(Heard::Final("À đi Đà Lạt chứ".into())).unwrap();
    r.until(|e| matches!(e, UiEvent::AssistantText { .. })).await;
    let asked = mind.asked.lock().unwrap().clone();
    assert!(asked[1].contains("Đà Lạt") && asked[1].contains("“Tìm vé tàu đi Nha Trang”"), "{asked:?}");
}

#[tokio::test]
async fn talks_to_an_openai_style_server_on_this_machine() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", server.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        for reply in [r#"{\"say\":\"Chào bạn\"}"#, r#"{\"say\":\"Nhớ chứ\"}"#, ""] {
            let (mut s, _) = server.accept().await.unwrap();
            let (mut got, mut buf) = (String::new(), vec![0; 65536]);
            while !got.contains("\"stream\"") || !got.trim_end().ends_with('}') {
                let n = s.read(&mut buf).await.unwrap();
                got.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            log.lock().unwrap().push(got);
            let (code, kind, body) = if reply.is_empty() { ("401 Unauthorized", "application/json", r#"{"error":{"message":"bad key"}}"#.to_string()) }
                else { ("200 OK", "text/event-stream", format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{reply}\"}}}}]}}\n\ndata: [DONE]\n\n")) };
            s.write_all(format!("HTTP/1.1 {code}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });
    let mind = oi_core::mind::EngineMind::new("openai-byok", "qwen3", &base, "").unwrap();
    assert_eq!(mind.turn("Tên bạn là Lee", "Chào", None, true).await.unwrap(), r#"{"say":"Chào bạn"}"#);
    assert_eq!(mind.turn("Tên bạn là Lee", "Nhớ không?", Some("AAAA"), false).await.unwrap(), r#"{"say":"Nhớ chứ"}"#);
    let why = mind.turn("Tên bạn là Lee", "Nữa", None, false).await.unwrap_err();
    assert!(why.contains("từ chối API key"), "{why}");
    let seen = seen.lock().unwrap();
    assert!(seen[0].contains("POST /v1/chat/completions") && seen[0].contains("qwen3"));
    assert!(seen[1].contains("Chào bạn") && seen[1].contains("data:image/jpeg;base64,AAAA"));
}

// ---- Gọi "Hi Lee" ----
fn nap(ms: u64) -> Option<Wake> { Some(Wake { learned: vec!["ha ly".into()], attention: Duration::from_millis(ms), asleep: true }) }

#[tokio::test]
async fn hears_nothing_until_called() {
    let (mut r, voice) = wake_rig("", 5000, None, nap(60_000)).await;
    for said in ["Mở Zalo.", "Tối nay ăn gì nhỉ, mình đi siêu thị nhé?", "Hai ly nước cam nhé."] {
        voice.send(Heard::Partial(said.into())).unwrap();
        voice.send(Heard::Pause).unwrap();
        voice.send(Heard::Final(said.into())).unwrap();
    }
    voice.send(Heard::Final("Hạ lì".into())).unwrap();
    let next = r.until(|e| !matches!(e, UiEvent::Hearing { .. })).await;
    assert_eq!(next, UiEvent::Overheard { text: "Mở Zalo.".into() }); // chỉ cụm ngắn, để người dùng có thể dạy
    r.until(|e| *e == UiEvent::Overheard { text: "Hạ lì".into() }).await;
    assert!(r.log().is_empty());

    // Gọi rồi ngừng, rồi mới ra lệnh.
    voice.send(Heard::Partial("Hai ly".into())).unwrap();
    voice.send(Heard::Pause).unwrap();
    r.until(|e| *e == UiEvent::Woke).await;
    voice.send(Heard::Final("Hai ly.".into())).unwrap();
    voice.send(Heard::Final("Mở Zalo.".into())).unwrap();
    r.until(done).await;
    assert_eq!(r.log(), ["open Zalo"]);
}

#[tokio::test]
async fn call_and_command_in_one_breath_then_back_to_sleep() {
    let (mut r, voice) = wake_rig("", 300, None, nap(300)).await;
    voice.send(Heard::Partial("Hi Lee".into())).unwrap();
    r.until(|e| *e == UiEvent::Woke).await;
    voice.send(Heard::Final("Hi Lee, mở ghi chú.".into())).unwrap();
    assert_eq!(r.until(|e| matches!(e, UiEvent::UserText { .. })).await, UiEvent::UserText { text: "mở ghi chú.".into() });
    r.until(done).await;
    r.until(|e| *e == UiEvent::Standby).await; // hết việc thì tự quay lại chờ, không tắt hẳn
    voice.send(Heard::Final("Mở Zalo.".into())).unwrap();
    r.until(|e| matches!(e, UiEvent::Overheard { .. })).await;
    assert_eq!(r.log(), ["open Notes"]);
    r.input.send(Input::Wake).await.unwrap(); // phím tắt cũng gọi được
    r.until(|e| *e == UiEvent::Woke).await;
}

#[tokio::test]
async fn stays_awake_while_working_and_sleeps_when_told() {
    let mind = Arc::new(Script { replies: Mutex::new(vec![r#"{"say":"Dạ"}"#]), slow: Mutex::new(true), ..Default::default() });
    let (mut r, voice) = wake_rig("", 200, Some(mind), nap(200)).await;
    voice.send(Heard::Final("Lee ơi, mai trời có mưa không?".into())).unwrap();
    r.until(|e| *e == UiEvent::Thinking { on: true }).await;
    let early = tokio::time::timeout(Duration::from_millis(900), r.until(|e| *e == UiEvent::Standby)).await;
    assert!(early.is_err(), "không được ngủ khi model chưa trả lời");
    voice.send(Heard::Final("Cảm ơn Lee".into())).unwrap();
    r.until(|e| *e == UiEvent::Standby).await;
}

#[tokio::test]
async fn a_mistaken_call_is_taken_back() {
    let (mut r, voice) = wake_rig("", 5000, None, nap(60_000)).await;
    voice.send(Heard::Partial("Hai ly".into())).unwrap();
    voice.send(Heard::Pause).unwrap();
    r.until(|e| *e == UiEvent::Woke).await;
    voice.send(Heard::Final("Hai ly nước cam nhé.".into())).unwrap();
    r.until(|e| *e == UiEvent::Standby).await;
}

// ---- Thiết bị trong nhà ----
/// Một Home Assistant tí hon: nhớ các lệnh đã nhận.
async fn tiny_house() -> (Arc<Home>, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = Arc::new(Home::new(&format!("http://{}", server.local_addr().unwrap()), "ma").unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let orders = log.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = server.accept().await.unwrap();
            let (mut got, mut buf) = (String::new(), vec![0; 65536]);
            loop {
                let n = s.read(&mut buf).await.unwrap();
                got.push_str(&String::from_utf8_lossy(&buf[..n]));
                let Some((head, body)) = got.split_once("\r\n\r\n") else { continue };
                let want = head.to_lowercase().split("content-length: ").nth(1).and_then(|l| l.lines().next()?.trim().parse().ok()).unwrap_or(0);
                if body.len() >= want { break; }
            }
            assert!(got.to_lowercase().contains("authorization: bearer ma"));
            let path = got.split(' ').nth(1).unwrap().to_string();
            let body = match path.as_str() {
                "/api/states" => json!([{"entity_id": "light.ban", "state": "on", "attributes": {"friendly_name": "Đèn bàn"}},
                    {"entity_id": "lock.chinh", "state": "locked", "attributes": {"friendly_name": "Cửa chính"}}]),
                "/api/template" => json!({"light.ban": "Phòng khách", "lock.chinh": ""}),
                _ => { orders.lock().unwrap().push(format!("{path} {}", got.split("\r\n\r\n").nth(1).unwrap())); json!([]) }
            }.to_string();
            s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });
    home.refresh().await.unwrap();
    (home, log)
}

#[tokio::test]
async fn runs_the_house_without_a_model_but_never_unlocks_alone() {
    let (home, log) = tiny_house().await;
    let (mut r, voice) = home_rig("", 5000, None, nap(60_000), Some(home)).await;
    voice.send(Heard::Final("Hai ly, tắt đèn phòng khách.".into())).unwrap(); // gọi và ra lệnh một hơi
    assert!(matches!(r.until(done).await, UiEvent::ToolFinished { ok: true, .. }));
    assert_eq!(log.lock().unwrap().as_slice(), [r#"/api/services/light/turn_off {"entity_id":["light.ban"]}"#]);
    voice.send(Heard::Final("Mở khoá cửa chính".into())).unwrap();
    let UiEvent::Confirm { id, label } = r.until(|e| matches!(e, UiEvent::Confirm { .. })).await else { unreachable!() };
    assert_eq!((label.as_str(), log.lock().unwrap().len()), ("Mở khoá Cửa chính", 1));
    r.confirms.answer(id, false);
    assert!(matches!(r.until(done).await, UiEvent::ToolFinished { ok: false, .. }));
    assert_eq!(log.lock().unwrap().len(), 1);
}
