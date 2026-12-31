// Tải model nghe tiếng Việt (khoảng 39 MB, một lần) và kiểm tra mã băm trước khi dùng.
import { createHash } from "node:crypto";
import { mkdir, readFile, rename, writeFile } from "node:fs/promises";

const base = "https://raw.githubusercontent.com/dkaraush/tinyasr/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models/";
const files = {
  "vi.tzf.gz": "3181dd5e2382c447fb09e204b90dd43f5cf93d44dab32ee20bb2b162cee139bb",
  "silero_vad.onnx.gz": "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
};
const dir = new URL("../src-tauri/models/", import.meta.url);
const hash = (data) => createHash("sha256").update(data).digest("hex");

await mkdir(dir, { recursive: true });
for (const [name, wanted] of Object.entries(files)) {
  const path = new URL(name, dir);
  if (await readFile(path).then((d) => hash(d) === wanted, () => false)) continue;
  console.log(`Đang tải ${name}…`);
  const reply = await fetch(base + name);
  if (!reply.ok) throw new Error(`Không tải được ${name}: HTTP ${reply.status}`);
  const data = Buffer.from(await reply.arrayBuffer());
  if (hash(data) !== wanted) throw new Error(`${name} tải về không đúng mã băm, đã bỏ`);
  await writeFile(new URL(name + ".part", dir), data);
  await rename(new URL(name + ".part", dir), path);
}
