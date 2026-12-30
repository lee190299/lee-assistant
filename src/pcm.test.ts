import { expect, test } from "vitest";
import { decodePcm16, Downsampler, encodePcm16 } from "./pcm";

test.each([48000, 44100, 16000])("giữ đúng độ dài và cao độ từ %i Hz", (rate) => {
  const down = new Downsampler(rate, 16000);
  const out: number[] = [];
  for (let n = 0; n < rate; n += 128) {
    const size = Math.min(128, rate - n);
    out.push(...down.push(Float32Array.from({ length: size }, (_, i) => Math.sin((2 * Math.PI * 440 * (n + i)) / rate))));
  }
  expect(Math.abs(out.length - 16000)).toBeLessThanOrEqual(2);
  const rises = out.filter((v, i) => i > 0 && out[i - 1] < 0 && v >= 0).length;
  expect(Math.abs(rises - 440)).toBeLessThanOrEqual(2);
});

test("PCM đi và về không đổi", () => {
  const back = decodePcm16(encodePcm16(Float32Array.from([0, 0.5, -0.5, 1, -1, 2])));
  [0, 0.5, -0.5, 1, -1, 1].forEach((v, i) => expect(back[i]).toBeCloseTo(v, 3));
});
