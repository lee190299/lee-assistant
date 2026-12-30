import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { Settings, type Info } from "./Settings";
import { useAssistant, type Phase } from "./useAssistant";

const STATUS: Record<Phase, string> = {
  off: "Bấm để nói",
  connecting: "Đang kết nối…",
  listening: "Đang nghe",
  speaking: "Đang trả lời",
};
const EXAMPLES = ["Mở Zalo", "Mở YouTube tìm nhạc Trịnh rồi bật bài đầu tiên", "Trong ghi chú, viết: mai mua sữa", "Cho âm lượng xuống 30"];

export function App() {
  const [info, setInfo] = useState<Info | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [draft, setDraft] = useState("");
  const a = useAssistant(info?.settings.halfDuplex ?? false);
  const on = a.phase !== "off";

  const reload = useCallback(async () => {
    const next = await invoke<Info>("get_info");
    setInfo(next);
    return next;
  }, []);
  useEffect(() => {
    void reload().then((i) => setShowSettings(!i.hasKey));
  }, [reload]);

  // Người dùng cấp quyền ở Cài đặt hệ thống rồi quay lại đây.
  useEffect(() => {
    const onFocus = () => void reload();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [reload]);

  const toggle = () => (on ? a.stop() : void a.start(true));
  const wake = useRef(toggle);
  wake.current = () => {
    if (!on) void a.start(true);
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
  }, [a.items, a.confirms]);

  const send = (text: string) => {
    const clean = text.trim();
    if (!clean) return;
    setDraft("");
    void a.sendText(clean);
  };

  if (!info) return null;
  if (showSettings)
    return <Settings info={info} onClose={() => setShowSettings(false)} onSaved={reload} />;

  return (
    <main>
      <header>
        <h1>Ơi</h1>
        <button className="quiet" onClick={() => { a.stop(); setShowSettings(true); }}>Cài đặt</button>
      </header>

      <div className="log" ref={log} aria-live="polite">
        {info.supported && !info.screenAccess && (
          <div className="notice">
            Để Ơi bấm và gõ trong ứng dụng khác, hãy bật Oi trong Cài đặt hệ thống → Quyền riêng tư & Bảo mật → Trợ năng, rồi mở lại Ơi.
            <button onClick={() => void invoke("request_screen_access")}>Mở phần cấp quyền</button>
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
      </div>

      {a.confirms.map((c) => (
        <section key={c.id} className="confirm" role="alertdialog" aria-label={c.label}>
          <strong>{c.label}?</strong>
          <span>Ơi chỉ làm khi bạn bấm Đồng ý.</span>
          <div>
            <button onClick={() => a.answer(c.id, false)}>Không</button>
            <button className="primary" onClick={() => a.answer(c.id, true)}>Đồng ý</button>
          </div>
        </section>
      ))}

      {a.notice && <p className={a.notice.error ? "notice error" : "notice"} role="status">{a.notice.text}</p>}

      <footer>
        <button className={`orb ${a.phase}`} style={{ "--level": a.level } as React.CSSProperties} onClick={toggle} aria-label={on ? "Dừng" : "Bắt đầu nói"}>
          <i /><i /><i /><i /><i />
        </button>
        <div className="status">
          <strong>{STATUS[a.phase]}</strong>
          <small>{on ? "Esc hoặc bấm để dừng" : info.hotkeyOk ? "Phím tắt ⌥⇧Space" : "Phím tắt ⌥⇧Space đang bị app khác dùng"}</small>
        </div>
        <form onSubmit={(e) => { e.preventDefault(); send(draft); }}>
          <input value={draft} onChange={(e) => setDraft(e.target.value)} placeholder="Hoặc gõ lệnh…" aria-label="Gõ lệnh" />
          <button disabled={!draft.trim()}>Gửi</button>
        </form>
      </footer>
    </main>
  );
}
