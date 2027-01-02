import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { ready, Settings, type Info } from "./Settings";
import { useAssistant, type Phase } from "./useAssistant";

const STATUS: Record<Phase, string> = {
  off: "Bấm để nói",
  standby: "Gọi “Hi Lee”",
  connecting: "Đang kết nối…",
  listening: "Đang nghe",
  thinking: "Đang nghĩ…",
  speaking: "Đang trả lời",
};
const EXAMPLES = ["Cuộn xuống từ từ cho tôi đọc", "Mở YouTube tìm nhạc Trịnh rồi bật bài đầu tiên", "Mở trang play2048.co rồi tự chơi", "Trong ghi chú, viết: mai mua sữa", "Cho âm lượng xuống 30"];

export function App() {
  const [info, setInfo] = useState<Info | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [draft, setDraft] = useState("");
  const [copied, setCopied] = useState(false);
  const a = useAssistant(info?.settings.halfDuplex ?? false);
  const hotkey = info?.platform === "macOS" ? "⌥⇧Space" : "Alt+Shift+Space";
  const standby = a.phase === "standby";
  const on = a.phase !== "off" && !standby;
  const wakeOn = !!info?.settings.wake;

  const reload = useCallback(async () => {
    const next = await invoke<Info>("get_info");
    setInfo(next);
    return next;
  }, []);
  useEffect(() => {
    void reload().then((i) => setShowSettings(!ready(i)));
  }, [reload]);

  // Người dùng cấp quyền ở Cài đặt hệ thống rồi quay lại đây.
  useEffect(() => {
    const onFocus = () => void reload();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [reload]);

  // Bật "Hi Lee" thì cứ rảnh là quay lại chờ gọi. Gặp lỗi (như chưa có quyền mic) thì dừng, đợi người dùng.
  const { start } = a;
  const idle = wakeOn && !showSettings && a.phase === "off" && !a.notice?.error;
  useEffect(() => {
    if (idle) void start(true, undefined, true);
  }, [idle, start]);

  const setWake = async (next: boolean) => {
    await invoke("set_wake", { on: next });
    await reload(); // trước khi dừng, kẻo phiên chờ tự mở lại theo lựa chọn cũ
    // Đang tắt mà bật lên thì phiên chờ tự mở, không có gì để dừng.
    if (!next || a.phase !== "off") a.stop();
  };
  const toggleWake = useRef(setWake);
  toggleWake.current = setWake;
  const wakeNow = useRef(wakeOn);
  wakeNow.current = wakeOn;
  useEffect(() => {
    const off = listen("toggle-wake", () => void toggleWake.current(!wakeNow.current));
    return () => void off.then((f) => f());
  }, []);
  const learn = async () => {
    await invoke("learn_wake", { heard: a.overheard });
    a.stop(); // mở lại phiên chờ với lời gọi mới
  };

  const toggle = () => (standby ? void invoke("wake_up") : on ? a.stop() : void a.start(true));
  const wake = useRef(toggle);
  wake.current = () => {
    if (a.phase === "off") void a.start(true);
  };
  useEffect(() => {
    const off = listen("wake", () => wake.current());
    return () => void off.then((f) => f());
  }, []);

  const { stop } = a;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && stop();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [stop]);

  const log = useRef<HTMLDivElement>(null);
  useEffect(() => {
    log.current?.scrollTo({ top: log.current.scrollHeight });
  }, [a.items, a.confirms, a.hearing]);

  const send = (text: string) => {
    const clean = text.trim();
    if (!clean) return;
    setDraft("");
    void a.sendText(clean);
  };

  const copyLog = () => {
    const lines = a.items.map((i) => (i.kind === "tool" ? `[${i.state}] ${i.label}${i.message ? ` → ${i.message}` : ""}` : `${i.kind}: ${i.text}`));
    const head = info && `Lee ${info.version}, ${info.platform} ${info.osVersion}, Trợ năng: ${info.screenAccess}, Ghi màn hình: ${info.sightAccess}, ${info.settings.provider === "gemini" ? `${info.settings.localEars ? "nghe trên máy, " : ""}${info.settings.model}` : `${info.settings.provider} ${info.settings.providerModel}`}`;
    void invoke("copy_text", { text: [head, a.notice?.text, ...lines].filter(Boolean).join("\n") }).then(() => setCopied(true));
  };

  if (!info) return null;
  if (showSettings)
    return <Settings info={info} onClose={() => setShowSettings(false)} onSaved={reload} />;

  return (
    <main>
      <header>
        <h1>Lee</h1>
        <span>
          {a.items.length > 0 && <button className="quiet" onClick={copyLog} onBlur={() => setCopied(false)}>{copied ? "Đã chép" : "Chép nhật ký"}</button>}
          <button className="quiet" role="switch" aria-checked={wakeOn} title="Mic luôn mở để chờ gọi; lời khác bị bỏ ngay trên máy" onClick={() => void setWake(!wakeOn)}>Hi Lee: {wakeOn ? "bật" : "tắt"}</button>
          <button className="quiet" onClick={() => { a.stop(); setShowSettings(true); }}>Cài đặt</button>
        </span>
      </header>

      <div className="log" ref={log} aria-live="polite">
        {info.supported && !info.screenAccess && (
          <div className="notice">
            Lee chưa có quyền Trợ năng nên chưa bấm, gõ hay cuộn được trong ứng dụng khác.
            <button onClick={() => { a.stop(); setShowSettings(true); }}>Cấp quyền</button>
          </div>
        )}
        {a.items.length === 0 && (
          <div className="examples">
            <p>Thử nói, hoặc bấm một câu:</p>
            {EXAMPLES.map((t) => <button key={t} onClick={() => send(t)}>{t}</button>)}
          </div>
        )}
        {a.items.map((item, i) =>
          item.kind === "tool" ? (
            <p key={i} className={`tool ${item.state}`}>
              <span aria-hidden>{item.state === "running" ? "…" : item.state === "ok" ? "✓" : "✕"}</span>
              <span>{item.label}{item.message && item.message !== item.label && <small>{item.message}</small>}</span>
            </p>
          ) : (
            <p key={i} className={item.kind}>{item.text}</p>
          ),
        )}
        {a.hearing && <p className="user hearing" aria-hidden>{a.hearing}</p>}
      </div>

      {a.confirms.map((c) => (
        <section key={c.id} className="confirm" role="alertdialog" aria-label={c.label}>
          <strong>{c.label}?</strong>
          <span>Lee chỉ làm khi bạn bấm Đồng ý.</span>
          <div>
            <button onClick={() => a.answer(c.id, false)}>Không</button>
            <button className="primary" onClick={() => a.answer(c.id, true)}>Đồng ý</button>
          </div>
        </section>
      ))}

      {standby && a.overheard && (
        <div className="notice">
          Vừa nghe: “{a.overheard}”
          <button onClick={() => void learn()}>Đó là tôi gọi Lee</button>
        </div>
      )}
      {a.notice && <p className={a.notice.error ? "notice error" : "notice"} role="status">{a.notice.text}</p>}

      <footer>
        <button className={`orb ${a.phase}`} style={{ "--level": a.level } as React.CSSProperties} onClick={toggle} aria-label={on ? "Dừng" : "Bắt đầu nói"}>
          <i /><i /><i /><i /><i />
        </button>
        <div className="status">
          <strong>{STATUS[a.phase]}</strong>
          <small>{on ? "Esc hoặc bấm để dừng" : standby ? `Hoặc bấm, hoặc ${hotkey}` : info.hotkeyOk ? `Phím tắt ${hotkey}` : `Phím tắt ${hotkey} đang bị app khác dùng`}</small>
        </div>
        <form onSubmit={(e) => { e.preventDefault(); send(draft); }}>
          <input value={draft} onChange={(e) => setDraft(e.target.value)} placeholder="Hoặc gõ lệnh…" aria-label="Gõ lệnh" />
          <button disabled={!draft.trim()}>Gửi</button>
        </form>
      </footer>
    </main>
  );
}
