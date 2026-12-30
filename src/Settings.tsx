import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";

export type Info = {
  settings: { model: string; visionModel: string; halfDuplex: boolean };
  models: string[];
  visionModels: string[];
  hasKey: boolean;
  keyError: string | null;
  hotkeyOk: boolean;
  platform: string;
  supported: boolean;
  screenAccess: boolean;
  sightAccess: boolean;
  version: string;
};

export function Settings({ info, onClose, onSaved }: { info: Info; onClose: () => void; onSaved: () => Promise<Info> }) {
  const [key, setKey] = useState("");
  const [settings, setSettings] = useState(info.settings);
  const [error, setError] = useState(info.keyError);

  const attempt = async (work: () => Promise<unknown>, close: boolean) => {
    try {
      await work();
      setKey("");
      const next = await onSaved();
      setError(next.keyError);
      if (close && next.hasKey) onClose();
    } catch (e) {
      setError(String(e));
    }
  };
  const save = () =>
    attempt(async () => {
      await invoke("save_settings", { settings });
      if (key.trim()) await invoke("save_api_key", { key });
    }, true);

  return (
    <main className="settings">
      <header>
        <h1>Cài đặt</h1>
        {info.hasKey && <button className="quiet" onClick={onClose}>Đóng</button>}
      </header>
      <form onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <label>
          API key Gemini
          <input type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)}
            placeholder={info.hasKey ? "Đã lưu. Nhập để thay key khác" : "Dán key vào đây"} />
          <small>Tạo key tại aistudio.google.com. Key được lưu trong kho mật khẩu của máy.</small>
        </label>
        {info.hasKey && (
          <button type="button" className="quiet danger" onClick={() => void attempt(() => invoke("save_api_key", { key: "" }), false)}>
            Xoá key đã lưu
          </button>
        )}
        <label>
          Model
          <select value={settings.model} onChange={(e) => setSettings({ ...settings, model: e.target.value })}>
            {info.models.map((m) => <option key={m}>{m}</option>)}
          </select>
        </label>
        <label>
          Model chơi game
          <select value={settings.visionModel} onChange={(e) => setSettings({ ...settings, visionModel: e.target.value })}>
            {info.visionModels.map((m, i) => <option key={m} value={m}>{m} ({i === 0 ? "nhanh" : "suy nghĩ kỹ hơn"})</option>)}
          </select>
          <small>Chơi game gọi Gemini liên tục. Key miễn phí có thể hết lượt giữa ván.</small>
        </label>
        <label className="check">
          <input type="checkbox" checked={settings.halfDuplex} onChange={(e) => setSettings({ ...settings, halfDuplex: e.target.checked })} />
          <span>Tắt mic khi Lee đang nói<small>Bật nếu dùng loa ngoài và Lee tự nghe thấy chính nó. Khi bật, bạn không chen ngang bằng giọng được.</small></span>
        </label>
        {error && <p className="notice error" role="alert">{error}</p>}
        <button className="primary" disabled={!info.hasKey && !key.trim()}>Lưu</button>
      </form>
      <Access info={info} onChanged={onSaved} onError={setError} />
      <p className="privacy">Khi bạn bật nghe, giọng nói và chữ trong cửa sổ Lee đang thao tác được gửi tới Google để xử lý. Khi chơi game, ảnh của cửa sổ đó cũng được gửi. Ô mật khẩu và app quản lý mật khẩu không bao giờ được đọc. Khi đã dừng, mic tắt hẳn.</p>
    </main>
  );
}

const ACCESS = [
  { kind: "control", name: "Trợ năng", why: "để bấm, gõ và cuộn trong ứng dụng khác", on: (i: Info) => i.screenAccess },
  { kind: "sight", name: "Ghi màn hình", why: "để nhìn và tự chơi game", on: (i: Info) => i.sightAccess },
];

function Access({ info, onChanged, onError }: { info: Info; onChanged: () => Promise<Info>; onError: (e: string) => void }) {
  const run = (command: string, kind?: string) =>
    void invoke(command, { kind }).then(onChanged).catch((e) => onError(String(e)));
  return (
    <section className="access">
      <strong>Quyền trên máy</strong>
      {ACCESS.map((a) => (
        <div key={a.kind}>
          <span>{a.name}: <b className={a.on(info) ? "ok" : "off"}>{a.on(info) ? "đã có" : "chưa có"}</b><small>{a.why}</small></span>
          {!a.on(info) && (
            <span className="buttons">
              <button type="button" onClick={() => run("request_access", a.kind)}>Cấp quyền</button>
              <button type="button" className="quiet" onClick={() => run("reset_access", a.kind)}>Đã bật mà vẫn báo thiếu?</button>
            </span>
          )}
        </div>
      ))}
      {(!info.screenAccess || !info.sightAccess) && (
        <button type="button" onClick={() => void invoke("restart")}>Mở lại Lee sau khi bật quyền</button>
      )}
    </section>
  );
}
