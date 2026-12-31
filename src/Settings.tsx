import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

export type Info = {
  settings: { model: string; visionModel: string; halfDuplex: boolean; localEars: boolean };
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
  osVersion: string;
  manualAccess: boolean;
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
      if (close && (next.hasKey || next.settings.localEars)) onClose();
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
        {(info.hasKey || info.settings.localEars) && <button className="quiet" onClick={onClose}>Đóng</button>}
      </header>
      <form onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <label className="check">
          <input type="checkbox" checked={settings.localEars} onChange={(e) => setSettings({ ...settings, localEars: e.target.checked })} />
          <span>Nghe ngay trên máy (TinyASR)<small>Lệnh ngắn như “mở Zalo”, “cuộn xuống” chạy ngay, không cần mạng hay key. Câu phức tạp mới gửi dạng chữ cho Gemini. Tắt đi nếu muốn Gemini nghe trực tiếp giọng bạn.</small></span>
        </label>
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
        <button className="primary" disabled={!info.hasKey && !key.trim() && !settings.localEars}>Lưu</button>
      </form>
      <Access info={info} onChanged={onSaved} />
      <p className="privacy">{info.settings.localEars ? "Giọng nói được xử lý ngay trên máy, không gửi đi đâu. Với câu cần Gemini, lời bạn (dạng chữ) và chữ trong cửa sổ Lee đang thao tác được gửi tới Google." : "Khi bạn bật nghe, giọng nói và chữ trong cửa sổ Lee đang thao tác được gửi tới Google để xử lý."} Khi chơi game, ảnh của cửa sổ đó cũng được gửi. Ô mật khẩu và app quản lý mật khẩu không bao giờ được đọc. Khi đã dừng, mic tắt hẳn.</p>
    </main>
  );
}

const ACCESS = [
  { kind: "control", name: "Trợ năng", why: "để bấm, gõ và cuộn trong ứng dụng khác", on: (i: Info) => i.screenAccess },
  { kind: "sight", name: "Ghi màn hình", why: "để nhìn và tự chơi game", on: (i: Info) => i.sightAccess },
];

function Steps({ info }: { info: Info }) {
  if (info.manualAccess)
    return (
      <ol>
        <li>Bấm <b>Mở trang cấp quyền</b>. Trang này tên tiếng Anh là <b>System &amp; App Protection Override</b>.</li>
        <li>Bấm dấu <b>+</b>, chọn <b>Lee</b> trong mục gần đây hoặc trong thư mục Applications.</li>
        <li>Chọn cho phép với <b>mọi ứng dụng</b> (tiếng Anh: <b>Override System Protections</b>).</li>
      </ol>
    );
  return (
    <ol>
      <li>Bấm <b>Mở trang cấp quyền</b>.</li>
      <li>Bật công tắc cạnh <b>Lee</b>. Không thấy Lee thì bấm dấu <b>+</b> và chọn Lee trong thư mục Applications.</li>
    </ol>
  );
}

function Access({ info, onChanged }: { info: Info; onChanged: () => Promise<Info> }) {
  const [error, setError] = useState("");
  const missing = !info.screenAccess || !info.sightAccess;
  // Người dùng bật quyền ở cửa sổ khác; tự cập nhật để họ biết đã được chưa.
  useEffect(() => {
    if (!missing) return;
    const timer = setInterval(() => void onChanged(), 1500);
    return () => clearInterval(timer);
  }, [missing, onChanged]);
  const run = (command: string, kind?: string) => {
    setError("");
    void invoke(command, { kind }).then(onChanged).catch((e) => setError(String(e)));
  };
  return (
    <section className="access">
      <strong>Quyền trên máy</strong>
      {ACCESS.map((a) => (
        <div key={a.kind}>
          <span>{a.name}: <b className={a.on(info) ? "ok" : "off"}>{a.on(info) ? "đã có" : "chưa có"}</b><small>{a.why}</small></span>
          {!a.on(info) && (
            <>
              {a.kind === "control" && <Steps info={info} />}
              <span className="buttons">
                <button type="button" className="primary" onClick={() => run("request_access", a.kind)}>Mở trang cấp quyền</button>
                {a.kind === "control" && <button type="button" onClick={() => run("reveal_app")}>Hiện Lee trong Finder</button>}
                <button type="button" className="quiet" onClick={() => run("reset_access", a.kind)}>Đã thêm mà vẫn báo thiếu? Xoá quyền cũ rồi làm lại</button>
              </span>
            </>
          )}
        </div>
      ))}
      {error && <p className="notice error" role="alert">{error}</p>}
      {missing && <button type="button" onClick={() => run("restart")}>Mở lại Lee sau khi bật quyền</button>}
    </section>
  );
}
