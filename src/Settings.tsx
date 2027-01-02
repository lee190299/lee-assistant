import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import { Audio } from "./audio";

export type Info = {
  hasHome: boolean;
  settings: { model: string; visionModel: string; halfDuplex: boolean; localEars: boolean; provider: string; providerModel: string; baseUrl: string; voice: string; wake: boolean; wakeNames: string[]; homeUrl: string };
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

type Provider = {
  id: string;
  label: string;
  model: string;
  models: string[];
  needsKey: boolean;
  installed: boolean;
  signedIn: boolean | null;
  why: string;
  todo: string;
};
type VoiceList = { voices: { id: string; label: string }[]; model: { state: "missing" | "downloading" | "ready" | "failed"; why?: string } };
export const ready = (i: Info) => i.hasKey || i.settings.localEars || i.settings.provider !== "gemini";

export function Settings({ info, onClose, onSaved }: { info: Info; onClose: () => void; onSaved: () => Promise<Info> }) {
  const [key, setKey] = useState("");
  const [settings, setSettings] = useState(info.settings);
  const [error, setError] = useState(info.keyError);

  const [providers, setProviders] = useState<Provider[]>([]);
  const [voices, setVoices] = useState<VoiceList | null>(null);
  const [heard, setHeard] = useState<{ text: string; state: "busy" | "ok" | "failed" } | null>(null);
  const [homeToken, setHomeToken] = useState("");
  const [homeTest, setHomeTest] = useState<{ text: string; state: "busy" | "ok" | "failed" } | null>(null);
  const [checked, setChecked] = useState(false);
  const [test, setTest] = useState<{ text: string; state: "busy" | "ok" | "failed" } | null>(null);

  const look = useCallback(async () => {
    // Lần đầu trả ngay danh sách có sẵn, lần sau hỏi từng CLI nên mất vài giây.
    setChecked(false);
    setProviders(await invoke<Provider[]>("list_providers", { live: false }));
    setProviders(await invoke<Provider[]>("list_providers", { live: true }));
    setChecked(true);
  }, []);
  useEffect(() => void look().catch((e) => setError(String(e))), [look]);

  useEffect(() => void invoke<VoiceList>("list_voices").then(setVoices).catch((e) => setError(String(e))), []);
  const hear = async () => {
    // Mở trong lúc bấm nút để WebKit cho phát tiếng.
    const audio = await Audio.open({ mic: false, onChunk: () => {}, onLevel: () => {}, onSpeaking: (on) => { if (!on) audio.close(); } });
    setHeard({ text: voices?.model.state === "ready" || settings.voice === "system" ? "Đang đọc…" : "Đang tải giọng đọc, khoảng 186 MB…", state: "busy" });
    try {
      const { data, rate } = await invoke<{ data: string; rate: number }>("try_voice", { name: settings.voice });
      audio.play(data, rate);
      setHeard(null);
    } catch (e) {
      audio.close();
      setHeard({ text: String(e), state: "failed" });
    }
    void invoke<VoiceList>("list_voices").then(setVoices);
  };

  const gemini = settings.provider === "gemini";
  const chosen = providers.find((p) => p.id === settings.provider);
  const savedHere = settings.provider === info.settings.provider && info.hasKey;
  const wantsKey = gemini || !!chosen?.needsKey;
  const change = (part: Partial<Info["settings"]>) => {
    setTest(null);
    setSettings({ ...settings, ...part });
  };
  const pick = (id: string) => {
    setKey("");
    change({ provider: id, providerModel: providers.find((p) => p.id === id)?.model ?? "" });
  };

  const attempt = async (work: () => Promise<unknown>, close: boolean) => {
    try {
      await work();
      setKey("");
      setHomeToken("");
      const next = await onSaved();
      setError(next.keyError);
      if (close && ready(next)) onClose();
    } catch (e) {
      setError(String(e));
    }
  };
  const save = () =>
    attempt(async () => {
      if (key.trim()) await invoke("save_api_key", { provider: settings.provider, key });
      if (homeToken.trim()) await invoke("save_api_key", { provider: "home-assistant", key: homeToken });
      await invoke("save_settings", { settings });
    }, true);
  const tryHome = async () => {
    setHomeTest({ text: "Đang nối…", state: "busy" });
    try {
      setHomeTest({ text: await invoke<string>("test_home", { url: settings.homeUrl, token: homeToken }), state: "ok" });
    } catch (e) {
      setHomeTest({ text: String(e), state: "failed" });
    }
  };
  const tryIt = async () => {
    setTest({ text: "Đang hỏi thử…", state: "busy" });
    try {
      setTest({ text: await invoke<string>("test_provider", { settings, key }), state: "ok" });
    } catch (e) {
      setTest({ text: String(e), state: "failed" });
    }
  };

  return (
    <main className="settings">
      <header>
        <h1>Cài đặt</h1>
        {ready(info) && <button className="quiet" onClick={onClose}>Đóng</button>}
      </header>
      <form onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <label>
          Model trả lời
          <select value={settings.provider} onChange={(e) => pick(e.target.value)}>
            <option value="gemini">Gemini Live (nói chuyện nhanh nhất)</option>
            {providers.map((p) => <option key={p.id} value={p.id}>{p.label}</option>)}
          </select>
          {!gemini && !chosen?.needsKey && <small>Dùng gói bạn đã đăng nhập trên máy này. Hạn mức và phí tính theo gói đó.</small>}
        </label>

        {chosen?.todo && (
          <div className="notice">
            {chosen.why}. Chạy lệnh này trong Terminal:
            <code>{chosen.todo}</code>
            <span className="buttons">
              <button type="button" onClick={() => void invoke("copy_text", { text: chosen.todo })}>Chép lệnh</button>
              <button type="button" disabled={!checked} onClick={() => void look()}>{checked ? "Kiểm tra lại" : "Đang kiểm tra…"}</button>
            </span>
          </div>
        )}

        {settings.provider === "openai-byok" && (
          <label>
            Địa chỉ API
            <input value={settings.baseUrl} onChange={(e) => change({ baseUrl: e.target.value })} placeholder="Bỏ trống là OpenAI" spellCheck={false} />
            <small>Model chạy trên máy: Ollama dùng http://localhost:11434/v1, LM Studio dùng http://localhost:1234/v1. OpenRouter: https://openrouter.ai/api/v1</small>
          </label>
        )}
        {wantsKey && (
          <label>
            API key
            <input type="password" autoComplete="off" value={key} onChange={(e) => { setKey(e.target.value); setTest(null); }}
              placeholder={savedHere ? "Đã lưu. Nhập để thay key khác" : "Dán key vào đây"} />
            <small>{gemini ? "Tạo key tại aistudio.google.com. " : settings.provider === "openai-byok" ? "Model chạy trên máy thì không cần key. " : "Tạo key tại platform.claude.com. "}Key được lưu trong kho mật khẩu của máy.</small>
          </label>
        )}
        {wantsKey && savedHere && (
          <button type="button" className="quiet danger" onClick={() => void attempt(() => invoke("save_api_key", { provider: settings.provider, key: "" }), false)}>
            Xoá key đã lưu
          </button>
        )}

        {gemini ? (
          <>
            <label>
              Model
              <select value={settings.model} onChange={(e) => change({ model: e.target.value })}>
                {info.models.map((m) => <option key={m}>{m}</option>)}
              </select>
            </label>
            <label>
              Model chơi game
              <select value={settings.visionModel} onChange={(e) => change({ visionModel: e.target.value })}>
                {info.visionModels.map((m, i) => <option key={m} value={m}>{m} ({i === 0 ? "nhanh" : "suy nghĩ kỹ hơn"})</option>)}
              </select>
              <small>Chơi game gọi Gemini liên tục. Key miễn phí có thể hết lượt giữa ván.</small>
            </label>
            <label className="check">
              <input type="checkbox" checked={settings.localEars || settings.wake} disabled={settings.wake} onChange={(e) => change({ localEars: e.target.checked })} />
              <span>Nghe ngay trên máy (TinyASR)<small>Lệnh ngắn như “mở Zalo”, “cuộn xuống” chạy ngay, không cần mạng hay key. Câu phức tạp mới gửi dạng chữ cho Gemini. Tắt đi nếu muốn Gemini nghe trực tiếp giọng bạn.</small></span>
            </label>
          </>
        ) : (
          <>
            <label>
              Tên model
              <input list="models" value={settings.providerModel} onChange={(e) => change({ providerModel: e.target.value })} placeholder={chosen?.model} spellCheck={false} />
              <datalist id="models">{chosen?.models.map((m) => <option key={m} value={m} />)}</datalist>
              <small>Chọn trong danh sách hoặc tự gõ. Model nhỏ thường nhanh hơn. Chơi game cần model xem được ảnh.</small>
            </label>
            <div className="test">
              <button type="button" disabled={test?.state === "busy"} onClick={() => void tryIt()}>Thử kết nối</button>
              {test && <span className={test.state} role="status">{test.text}</span>}
            </div>
            <label>
              Giọng đọc
              <select value={settings.voice} onChange={(e) => change({ voice: e.target.value })}>
                {voices?.voices.map((v) => <option key={v.id} value={v.id}>{v.label}</option>)}
                <option value="system">Giọng của macOS</option>
              </select>
              {settings.voice !== "system" && voices && voices.model.state !== "ready" && (
                <small>
                  {voices.model.state === "downloading" ? "Đang tải giọng VieNeu-TTS. " : voices.model.state === "failed" ? `Lần trước bị lỗi: ${voices.model.why} ` : "VieNeu-TTS cần tải khoảng 186 MB một lần khi dùng lần đầu. "}
                  Trong lúc chờ, Lee dùng giọng của macOS.
                </small>
              )}
            </label>
            <div className="test">
              <button type="button" disabled={heard?.state === "busy"} onClick={() => void hear()}>Nghe thử</button>
              {heard && <span className={heard.state} role="status">{heard.text}</span>}
            </div>
          </>
        )}
        <label className="check">
          <input type="checkbox" checked={settings.wake} onChange={(e) => change({ wake: e.target.checked })} />
          <span>Luôn chờ gọi “Hi Lee”<small>Mic mở suốt khi app chạy, kể cả lúc đóng cửa sổ. Mọi lời trước khi gọi chỉ được nghe trên máy rồi bỏ, không lưu, không gửi đi. Gọi xong, Lee nghe tiếp đến khi yên lặng 20 giây.</small></span>
        </label>
        {settings.wakeNames.length > 0 && (
          <p className="learned">
            Lời gọi đã dạy: {settings.wakeNames.map((n) => `“${n}”`).join(", ")}{" "}
            <button type="button" className="quiet danger" onClick={() => change({ wakeNames: [] })}>Quên hết</button>
          </p>
        )}
        <label className="check">
          <input type="checkbox" checked={settings.halfDuplex} onChange={(e) => change({ halfDuplex: e.target.checked })} />
          <span>Tắt mic khi Lee đang nói<small>Bật nếu dùng loa ngoài và Lee tự nghe thấy chính nó. Khi bật, bạn không chen ngang bằng giọng được.</small></span>
        </label>
        <fieldset>
          <legend>Thiết bị trong nhà (không bắt buộc)</legend>
          <label>
            Địa chỉ Home Assistant
            <input value={settings.homeUrl} onChange={(e) => { setHomeTest(null); change({ homeUrl: e.target.value }); }} placeholder="http://homeassistant.local:8123" spellCheck={false} />
          </label>
          {settings.homeUrl.trim() && (
            <>
              <label>
                Mã truy cập
                <input type="password" autoComplete="off" value={homeToken} onChange={(e) => { setHomeTest(null); setHomeToken(e.target.value); }}
                  placeholder={info.hasHome ? "Đã lưu. Nhập để thay mã khác" : "Dán mã vào đây"} />
                <small>Trong Home Assistant: bấm tên bạn ở góc dưới trái → Bảo mật → Mã truy cập dài hạn → Tạo mã. Mã được lưu trong kho mật khẩu của máy.</small>
              </label>
              <div className="test">
                <button type="button" disabled={homeTest?.state === "busy"} onClick={() => void tryHome()}>Nối thử</button>
                {homeTest && <span className={homeTest.state} role="status">{homeTest.text}</span>}
              </div>
            </>
          )}
        </fieldset>
        {error && <p className="notice error" role="alert">{error}</p>}
        <button className="primary" disabled={gemini && !savedHere && !key.trim() && !settings.localEars}>Lưu</button>
      </form>
      <Access info={info} onChanged={onSaved} />
      <p className="privacy">{gemini && !settings.localEars && !settings.wake
        ? "Khi bạn bật nghe, giọng nói và chữ trong cửa sổ Lee đang thao tác được gửi tới Google để xử lý."
        : `Giọng nói được xử lý ngay trên máy, không gửi đi đâu. Với câu phức tạp, lời bạn (dạng chữ) và chữ trong cửa sổ Lee đang thao tác được gửi tới ${gemini ? "Google" : chosen?.label ?? "model bạn chọn"}.`} Khi chơi game, ảnh của cửa sổ đó cũng được gửi. Ô mật khẩu và app quản lý mật khẩu không bao giờ được đọc. Khi đã dừng, mic tắt hẳn.</p>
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
