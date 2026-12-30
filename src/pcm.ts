/** Hạ tần số mẫu bằng trung bình từng đoạn, giữ phần lẻ giữa các khối. */
export class Downsampler {
  private carry = new Float32Array(0);
  private offset = 0;
  constructor(private from: number, private to: number) {}

  push(block: Float32Array): Float32Array {
    const data = new Float32Array(this.carry.length + block.length);
    data.set(this.carry);
    data.set(block, this.carry.length);
    const step = this.from / this.to;
    const out: number[] = [];
    let pos = this.offset;
    while (pos + step <= data.length) {
      const start = Math.floor(pos);
      const end = Math.max(start + 1, Math.floor(pos + step));
      let sum = 0;
      for (let i = start; i < end; i++) sum += data[i];
      out.push(sum / (end - start));
      pos += step;
    }
    const keep = Math.floor(pos);
    this.carry = data.slice(keep);
    this.offset = pos - keep;
    return Float32Array.from(out);
  }
}

export function encodePcm16(samples: Float32Array): string {
  const view = new DataView(new ArrayBuffer(samples.length * 2));
  samples.forEach((s, i) => view.setInt16(i * 2, Math.max(-1, Math.min(1, s)) * 0x7fff, true));
  let binary = "";
  for (let i = 0; i < view.byteLength; i++) binary += String.fromCharCode(view.getUint8(i));
  return btoa(binary);
}

export function decodePcm16(base64: string): Float32Array<ArrayBuffer> {
  const binary = atob(base64);
  const out = new Float32Array(binary.length >> 1);
  for (let i = 0; i < out.length; i++) {
    const value = binary.charCodeAt(i * 2) | (binary.charCodeAt(i * 2 + 1) << 8);
    out[i] = (value >= 0x8000 ? value - 0x10000 : value) / 0x8000;
  }
  return out;
}
