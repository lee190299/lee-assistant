import { decodePcm16, Downsampler, encodePcm16 } from "./pcm";

const SEND_RATE = 16000;
const CHUNK = SEND_RATE * 0.08;

const processing = (on: boolean) => ({ echoCancellation: on, noiseSuppression: on, autoGainControl: on });

export class Audio {
  /** Bật khi dùng loa ngoài: không gửi mic lúc trợ lý đang nói. */
  halfDuplex = false;
  private playing = new Set<AudioBufferSourceNode>();
  private playUntil = 0;
  private closed = false;
  private conversing = true;

  private constructor(
    private context: AudioContext,
    private stream: MediaStream | null,
    private onSpeaking: (speaking: boolean) => void,
  ) {}

  static async open(opts: {
    mic: boolean;
    /** Chỉ chờ gọi tên: để nguyên tiếng mic, vì khử vọng của macOS làm nhỏ nhạc và video đang phát. */
    standby?: boolean;
    onChunk: (base64: string) => void;
    onLevel: (level: number) => void;
    onSpeaking: (speaking: boolean) => void;
  }): Promise<Audio> {
    // Xin mic trước: WebKit cho phát tiếng không cần cú bấm khi trang đang thu âm.
    const stream = opts.mic
      ? await navigator.mediaDevices.getUserMedia({
          audio: { ...processing(!opts.standby), channelCount: 1 },
        })
      : null;
    const context = new AudioContext();
    const audio = new Audio(context, stream, opts.onSpeaking);
    audio.conversing = !opts.standby;
    try {
      await context.resume();
      if (stream) await audio.capture(stream, opts.onChunk, opts.onLevel);
      return audio;
    } catch (error) {
      audio.close();
      throw error;
    }
  }

  private async capture(stream: MediaStream, onChunk: (b: string) => void, onLevel: (n: number) => void) {
    const down = new Downsampler(this.context.sampleRate, SEND_RATE);
    let pending: number[] = [];
    const onBlock = (block: Float32Array) => {
      if (this.closed) return;
      pending.push(...down.push(block));
      if (pending.length < CHUNK) return;
      const samples = Float32Array.from(pending);
      pending = [];
      onLevel(Math.min(1, Math.sqrt(samples.reduce((s, v) => s + v * v, 0) / samples.length) * 6));
      onChunk(encodePcm16(this.halfDuplex && this.playing.size ? new Float32Array(samples.length) : samples));
    };
    const source = this.context.createMediaStreamSource(stream);
    const silent = this.context.createGain();
    silent.gain.value = 0;
    silent.connect(this.context.destination);
    try {
      await this.context.audioWorklet.addModule("/capture-worklet.js");
      const node = new AudioWorkletNode(this.context, "capture");
      node.port.onmessage = (e: MessageEvent<Float32Array>) => onBlock(e.data);
      source.connect(node).connect(silent);
    } catch {
      // Dự phòng cho WebView không nạp được worklet.
      const node = this.context.createScriptProcessor(2048, 1, 1);
      node.onaudioprocess = (e) => onBlock(e.inputBuffer.getChannelData(0).slice());
      source.connect(node).connect(silent);
    }
  }

  /** Bật khử vọng khi trò chuyện, tắt khi chỉ chờ gọi. Máy không đổi được thì giữ nguyên. */
  converse(on: boolean) {
    if (this.conversing === on) return;
    this.conversing = on;
    void this.stream?.getAudioTracks()[0]?.applyConstraints(processing(on)).catch(() => {});
  }

  /** Tiếng "ting" ngắn: đã nghe gọi. */
  chime() {
    if (this.closed) return;
    const [now, tone, gain] = [this.context.currentTime, this.context.createOscillator(), this.context.createGain()];
    tone.frequency.setValueAtTime(660, now);
    tone.frequency.setValueAtTime(990, now + 0.09);
    gain.gain.setValueAtTime(0.12, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.25);
    tone.connect(gain).connect(this.context.destination);
    tone.start(now);
    tone.stop(now + 0.26);
  }

  play(base64: string, rate: number) {
    if (this.closed) return;
    const samples = decodePcm16(base64);
    if (!samples.length) return;
    const buffer = this.context.createBuffer(1, samples.length, rate);
    buffer.copyToChannel(samples, 0);
    const node = this.context.createBufferSource();
    node.buffer = buffer;
    node.connect(this.context.destination);
    const start = Math.max(this.context.currentTime + 0.05, this.playUntil);
    this.playUntil = start + buffer.duration;
    if (!this.playing.size) this.onSpeaking(true);
    this.playing.add(node);
    node.onended = () => {
      if (this.playing.delete(node) && !this.playing.size) this.onSpeaking(false);
    };
    node.start(start);
  }

  /** Người dùng chen ngang: im ngay. */
  flush() {
    const nodes = [...this.playing];
    this.playing.clear();
    nodes.forEach((n) => n.stop());
    this.playUntil = 0;
    if (nodes.length) this.onSpeaking(false);
  }

  close() {
    if (this.closed) return;
    this.flush();
    this.closed = true;
    this.stream?.getTracks().forEach((t) => t.stop());
    void this.context.close();
  }
}

export function micError(error: unknown): string {
  const name = error instanceof DOMException ? error.name : "";
  if (name === "NotAllowedError") return "Chưa có quyền micro. Mở Cài đặt hệ thống → Quyền riêng tư & Bảo mật → Micro, rồi bật Lee.";
  if (name === "NotFoundError") return "Không tìm thấy micro. Mac mini cần cắm micro ngoài hoặc tai nghe.";
  return `Không mở được micro: ${error instanceof Error ? error.message : String(error)}`;
}
