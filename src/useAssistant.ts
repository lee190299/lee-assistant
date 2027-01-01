import { Channel, invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { Audio, micError } from "./audio";

type UiEvent =
  | { type: "connecting" | "listening" | "standby" | "woke" | "interrupted" | "turnComplete" }
  | { type: "ended"; reason: string | null; error: boolean }
  | { type: "audio"; data: string; rate: number }
  | { type: "thinking"; on: boolean }
  | { type: "overheard"; text: string }
  | { type: "hearing"; text: string }
  | { type: "notice"; text: string; error: boolean }
  | { type: "userText" | "assistantText"; text: string }
  | { type: "confirm" | "toolStarted"; id: number; label: string }
  | { type: "toolProgress"; id: number; message: string }
  | { type: "toolFinished"; id: number; ok: boolean; message: string };

export type Item =
  | { kind: "user" | "assistant"; text: string; open: boolean }
  | { kind: "tool"; id: number; label: string; state: "running" | "ok" | "failed"; message?: string };
export type Phase = "off" | "standby" | "connecting" | "listening" | "thinking" | "speaking";

function addText(items: Item[], kind: "user" | "assistant", text: string): Item[] {
  // Gỡ đúng câu đang mở, kể cả khi có dòng công cụ chen giữa.
  const index = items.findLastIndex((i) => i.kind === kind && i.open);
  if (index < 0) return [...items, { kind, text: text.trimStart(), open: true }];
  return items.map((item, i) => (i === index && item.kind === kind ? { ...item, text: item.text + text } : item));
}
const closeTexts = (items: Item[]) => items.map((i) => (i.kind === "tool" || !i.open ? i : { ...i, open: false }));

export function useAssistant(halfDuplex: boolean) {
  const [items, setItems] = useState<Item[]>([]);
  const [live, setLive] = useState<"off" | "standby" | "connecting" | "listening">("off");
  const [speaking, setSpeaking] = useState(false);
  const [level, setLevel] = useState(0);
  const [thinking, setThinking] = useState(false);
  const [hearing, setHearing] = useState("");
  /** Cụm ngắn nghe được lúc chờ gọi, có thể chính là lời gọi bị nghe sai. */
  const [overheard, setOverheard] = useState("");
  const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(null);
  const [confirms, setConfirms] = useState<{ id: number; label: string }[]>([]);
  const audio = useRef<Audio | null>(null);
  const run = useRef(0); // tăng mỗi lần bật/tắt; sự kiện của phiên cũ bị bỏ qua

  useEffect(() => {
    if (audio.current) audio.current.halfDuplex = halfDuplex;
  }, [halfDuplex, live]);

  const cleanUp = useCallback(() => {
    run.current++;
    audio.current?.close();
    audio.current = null;
    setLive("off");
    setSpeaking(false);
    setLevel(0);
    setHearing("");
    setThinking(false);
    setOverheard("");
    setConfirms([]);
    setItems((all) =>
      closeTexts(all).map((i) => (i.kind === "tool" && i.state === "running" ? { ...i, state: "failed", message: "Đã dừng" } : i)),
    );
  }, []);

  const stop = useCallback(() => {
    cleanUp();
    void invoke("stop_session");
  }, [cleanUp]);

  const start = useCallback(
    async (mic: boolean, firstText?: string, asleep = false) => {
      const me = ++run.current;
      setNotice(null);
      setLive(asleep ? "standby" : "connecting");
      const onEvent = (e: UiEvent) => {
        if (run.current !== me) return;
        switch (e.type) {
          case "connecting":
            return asleep ? undefined : setLive("connecting");
          case "listening":
            return setLive("listening");
          case "standby":
            audio.current?.converse(false);
            return setLive("standby");
          case "woke":
            setOverheard("");
            setNotice(null);
            return audio.current?.chime();
          case "overheard":
            return setOverheard(e.text);
          case "audio":
            return audio.current?.play(e.data, e.rate);
          case "interrupted":
            audio.current?.flush();
            return setItems(closeTexts);
          case "turnComplete":
            return setItems(closeTexts);
          case "thinking":
            return setThinking(e.on);
          case "hearing":
            return setHearing(e.text);
          case "notice":
            return setNotice({ text: e.text, error: e.error });
          case "userText":
            audio.current?.converse(true); // nói xong mới đổi, kẻo mất tiếng giữa câu
            setNotice(null);
            return setItems((all) => addText(all, "user", e.text));
          case "assistantText":
            return setItems((all) => addText(all, "assistant", e.text));
          case "confirm":
            return setConfirms((all) => [...all, e]);
          case "toolStarted":
            setConfirms((all) => all.filter((c) => c.id !== e.id));
            return setItems((all) => [...all, { kind: "tool", id: e.id, label: e.label, state: "running" }]);
          case "toolProgress":
            return setItems((all) =>
              all.map((i) => (i.kind === "tool" && i.id === e.id && i.state === "running" ? { ...i, message: e.message } : i)),
            );
          case "toolFinished": {
            setConfirms((all) => all.filter((c) => c.id !== e.id));
            const state = e.ok ? "ok" : "failed";
            return setItems((all) =>
              all.some((i) => i.kind === "tool" && i.id === e.id)
                ? all.map((i) => (i.kind === "tool" && i.id === e.id ? { ...i, state, message: e.message } : i))
                : [...all, { kind: "tool", id: e.id, label: e.message, state }],
            );
          }
          case "ended":
            cleanUp();
            if (e.reason) setNotice({ text: e.reason, error: e.error });
        }
      };
      try {
        const opened = await Audio.open({
          mic,
          standby: asleep,
          onChunk: (data) => run.current === me && void invoke("send_audio", { data }),
          onLevel: setLevel,
          onSpeaking: setSpeaking,
        });
        if (run.current !== me) return opened.close(); // đã bấm dừng trong lúc xin quyền
        opened.halfDuplex = halfDuplex;
        audio.current = opened;
      } catch (error) {
        if (run.current !== me) return;
        cleanUp();
        return setNotice({ text: micError(error), error: true });
      }
      try {
        const events = new Channel<UiEvent>();
        events.onmessage = onEvent;
        await invoke("start_session", { events, asleep });
        if (run.current !== me) return void invoke("stop_session");
        if (firstText) await invoke("send_text", { text: firstText });
      } catch (error) {
        if (run.current !== me) return;
        stop();
        setNotice({ text: String(error), error: true });
      }
    },
    [cleanUp, halfDuplex, stop],
  );

  const sendText = useCallback(
    async (text: string) => {
      setItems((all) => [...closeTexts(all), { kind: "user", text, open: false }]);
      if (live === "off") return start(false, text);
      audio.current?.flush();
      await invoke("send_text", { text }).catch((e) => setNotice({ text: String(e), error: true }));
    },
    [live, start],
  );

  const answer = useCallback((id: number, allow: boolean) => {
    setConfirms((all) => all.filter((c) => c.id !== id));
    void invoke("answer_confirm", { id, allow });
  }, []);

  const phase: Phase = live !== "listening" ? live : speaking ? "speaking" : thinking ? "thinking" : live;
  return { items, phase, level, hearing, overheard, notice, confirms, start, stop, sendText, answer };
}
