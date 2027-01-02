# Lee: trợ lý giọng nói tiếng Việt cho máy tính

Nói một câu tiếng Việt, Lee mở app, bấm, gõ, cuộn trang giúp bạn rồi trả lời bằng giọng nói.

*Lee is an open-source Vietnamese voice assistant that operates your Mac: it opens apps, clicks, types and scrolls for you.
Speech recognition runs on-device; you choose the model that handles complex requests.*

![Giao diện Lee: mở Zalo xong và hỏi trước khi gửi tin nhắn](docs/lee.png)

<sub>Ảnh minh hoạ giao diện.</sub>

> **Bản thử nghiệm.** Lee điều khiển máy thật của bạn và có thể nghe nhầm, bấm nhầm. Đừng dùng khi đang mở tài liệu quan trọng chưa lưu.

## Làm được gì

| Bạn nói | Lee làm |
|---|---|
| "Mở Zalo" · "Tắt trình duyệt đi" | Mở, thoát ứng dụng |
| "Cuộn xuống" · "Cuộn từ từ cho tôi đọc" · "Lên đầu trang" | Cuộn trang |
| "Âm lượng ba mươi" · "Tắt tiếng" · "Tạm dừng" | Chỉnh âm thanh, video |
| "Trên YouTube tìm nhạc Trịnh rồi bật bài đầu tiên" | Làm nhiều bước liền nhau |
| "Trong ghi chú, viết: mai mua sữa" | Bấm và gõ trong app khác |
| "Bật đèn phòng khách" · "Điều hoà 26 độ" · "Tắt hết đèn" | Điều khiển thiết bị trong nhà, [nếu có Home Assistant](#thiết-bị-trong-nhà) |
| "Mở trang 2048 rồi tự chơi" | Nhìn màn hình và tự chơi game chậm |

Lệnh ngắn (các dòng 1 đến 3) chạy ngay trên máy, không cần mạng hay API key. Câu phức tạp cần một model AI, [chọn bên dưới](#chọn-model).

## Cần gì

- Mac chạy **macOS 14** trở lên. Lee được phát triển và dùng thử trên Mac chip Apple; chưa thử trên Mac Intel.
- Micro. Mac mini không có sẵn micro: dùng tai nghe, webcam hoặc micro ngoài.
- Khoảng 5 GB trống để build lần đầu.

**Windows 10/11 (64-bit)** ở mức thử nghiệm: mở app, đọc và gõ trong cửa sổ được kiểm tra tự động mỗi lần đổi mã, nhưng micro và giọng nói chưa ai thử trên máy thật. Rất cần người dùng thử.

## Cài đặt

Nếu trang [Releases](https://github.com/lee190299/lee-assistant/releases) có bản tải sẵn thì dùng bản đó, kèm hướng dẫn ngay ở đó, rồi sang bước 3.

Không thì tự build. Mở **Terminal** và làm từng bước (Windows: cài Rust và Node.js, rồi thay `npm run mac` bằng `npx tauri build --bundles nsis`):

**1. Cài công cụ** (bỏ qua thứ đã có)

```bash
xcode-select --install                                            # công cụ của Apple
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh    # Rust 1.92 trở lên
```

Cài thêm **Node.js 22** trở lên từ [nodejs.org](https://nodejs.org), rồi mở cửa sổ Terminal mới.

**2. Tải và build Lee**

```bash
git clone https://github.com/lee190299/lee-assistant.git
cd lee-assistant
npm install
npm run mac
```

Lần đầu mất khá lâu, và tự tải model nghe (khoảng 39 MB). Xong thì Lee nằm trong Applications và tự mở.

**3. Cấp quyền.** Bấm **Cài đặt** trong Lee:

| Quyền | Để làm gì |
|---|---|
| Trợ năng | Bấm, gõ, cuộn trong app khác |
| Ghi màn hình | Nhìn cửa sổ và tự chơi game |
| Micro | Nghe bạn nói; macOS hỏi khi bạn bấm nghe lần đầu |

Từ macOS 27.3, trang Trợ năng tên là **System & App Protection Override**: bấm **+**, chọn Lee, rồi chọn
**Override System Protections**. Nút trong Lee mở đúng trang này. Cấp xong bấm **Mở lại Lee**.

**4. Nói thử.** Bấm nút tròn hoặc **⌥⇧Space**, rồi nói "mở ghi chú".

**Cập nhật bản mới:** `git pull` rồi `npm run mac`.

## Gọi "Hi Lee"

Bấm **Hi Lee: tắt** ở đầu cửa sổ để bật. Từ đó chỉ cần gọi **"Hi Lee"** hoặc **"Lee ơi"**, chờ tiếng *ting* rồi nói.
Lee nghe tiếp đến khi yên lặng 20 giây, rồi quay lại chờ. Nói "cảm ơn Lee" để Lee nghỉ ngay.

- **Lee không nghe ra?** Model nghe chỉ biết tiếng Việt nên có khi chép "Hi Lee" thành "hà ly". Khi đó trên màn hình hiện
  *Vừa nghe: "Hà ly"*; bấm **Đó là tôi gọi Lee** để dạy. Dạy vài lần là quen giọng bạn.
- Mic mở suốt khi bật, kể cả lúc đóng cửa sổ, nên macOS luôn hiện chấm cam. Mọi lời trước khi gọi chỉ được nghe trên máy rồi bỏ:
  không lưu, không gửi đi.
- Tắt nhanh: bấm lại nút đó, hoặc chọn **Bật/tắt chờ gọi "Hi Lee"** ở biểu tượng Lee trên thanh menu.

## Thiết bị trong nhà

Lee điều khiển đèn, quạt, điều hoà, rèm, tivi, khoá, robot hút bụi... qua [Home Assistant](https://www.home-assistant.io),
phần mềm miễn phí gom thiết bị của nhiều hãng về một chỗ. Bạn cần có Home Assistant đang chạy trước.

1. Trong Home Assistant: bấm tên bạn ở góc dưới trái → **Bảo mật** → **Mã truy cập dài hạn** → **Tạo mã**.
2. Trong Lee: **Cài đặt → Thiết bị trong nhà**, điền địa chỉ (thường là `http://homeassistant.local:8123`) và mã, bấm **Nối thử** rồi **Lưu**.

- Lệnh như "bật đèn phòng khách" chạy ngay, không cần AI. Đặt tên thiết bị và phòng bằng tiếng Việt thì Lee hiểu tốt nhất.
- Lee **luôn hỏi trước** khi mở khoá, mở cửa ra vào hay cửa cuốn, bật bếp, bình nóng lạnh, máy sưởi (nhận ra qua tên thiết bị), và chạy kịch bản.
- Lee không đụng tới báo động, còi và van. Thiết bị bạn ẩn trong Home Assistant cũng không hiện ở đây.
- Nên tạo riêng cho Lee một tài khoản Home Assistant. Tài khoản không phải quản trị viên vẫn dùng được, nhưng Lee không biết tên phòng.

## Chọn model

Vào **Cài đặt → Model trả lời**, chọn rồi **Lưu**. Với lựa chọn khác Gemini Live, có nút **Thử kết nối**.

| Lựa chọn | Cần gì |
|---|---|
| **Gemini Live** (mặc định) | API key từ [Google AI Studio](https://aistudio.google.com). Trả lời nhanh nhất, bằng giọng của Gemini |
| **API kiểu OpenAI** | Key của OpenAI, OpenRouter... |
| **Model trên máy** | Chọn "API kiểu OpenAI", điền `http://localhost:11434/v1` (Ollama) hoặc `http://localhost:1234/v1` (LM Studio). Không cần key |
| **API Anthropic** | API key từ [Claude Console](https://platform.claude.com) |
| **ChatGPT qua Codex** | Gói ChatGPT. `npm install -g @openai/codex` rồi `codex login` |
| **Gemini qua Antigravity** | CLI `agy` bản 1.5.28 trở lên, rồi `agy login` |
| **Claude qua Claude Code** | `npm install -g @anthropic-ai/claude-code` rồi `claude auth login` |

Ba lựa chọn cuối chạy CLI chính thức bạn tự cài và tự đăng nhập; Lee không đọc hay lưu thông tin đăng nhập. Phí, hạn mức và
điều khoản là giữa bạn và nhà cung cấp, nên hãy xem họ có cho dùng theo cách này không. Với Claude, Anthropic khuyên app của bên
thứ ba dùng API key ([quy định](https://code.claude.com/docs/en/legal-and-compliance)). Muốn chắc chắn thì dùng API key.

**Giọng đọc.** Trừ Gemini Live, Lee đọc câu trả lời ngay trên máy bằng VieNeu-TTS, có 33 giọng Bắc, Trung, Nam.
Lần đầu Lee tải thêm khoảng 186 MB từ Hugging Face; trong lúc chờ thì dùng giọng tiếng Việt của macOS nếu có.

## Riêng tư

| Dữ liệu | Đi đâu |
|---|---|
| Lời nói khi đang chờ "Hi Lee" | Chỉ nghe trên máy rồi bỏ |
| Giọng nói | Xử lý ngay trên máy. Chỉ gửi tới Google nếu bạn chọn Gemini Live **và** tắt "Nghe ngay trên máy" |
| Câu phức tạp (dạng chữ) | Gửi tới model bạn chọn |
| Chữ trong cửa sổ đang thao tác | Gửi tới model khi nó cần đọc màn hình |
| Ảnh cửa sổ game | Gửi tới model khi Lee tự chơi |
| Tên và trạng thái thiết bị trong nhà | Từ Home Assistant của bạn. Chỉ gửi tới model khi câu lệnh cần AI |
| API key, mã Home Assistant | Lưu trong Keychain của macOS |

Lee không có máy chủ riêng. Chọn model trên máy thì các câu phức tạp cũng không rời khỏi máy, trừ khi bạn nhờ Lee mở web.

## An toàn

Lee **luôn hỏi và chờ bạn bấm Đồng ý** trước khi:

- mở khoá, mở cửa, bật đồ toả nhiệt trong nhà
- bấm nút gửi, xoá, mua, thanh toán, chuyển tiền, đăng, xác nhận, gọi, hoặc nút không có tên
- nhấn Enter ngoài ô tìm kiếm và thanh địa chỉ
- đóng cửa sổ, thoát ứng dụng, dùng phím tắt lạ

Lee không thao tác trong ô mật khẩu và app quản lý mật khẩu. Các luật này dựa vào tên nút nên không thể đúng mọi lúc: hãy để mắt khi Lee làm việc.

**Dừng ngay:** nói "dừng lại", hoặc nhấn **⌥⇧Space**, **Esc**, nút tròn. Mic tự tắt khi lâu không nghe thấy gì, trừ khi bạn bật "Hi Lee".

Đừng cho Lee chơi game online có xếp hạng: nhiều game khoá tài khoản dùng công cụ tự chơi.

## Gặp trục trặc

| Hiện tượng | Cách xử lý |
|---|---|
| Đã bật quyền mà vẫn báo thiếu | macOS gắn quyền với từng bản build. Bấm **Đã thêm mà vẫn báo thiếu?** trong Cài đặt rồi cấp lại. Có chứng chỉ Apple Development thì quyền được giữ qua các lần build |
| Không nghe thấy gì | Kiểm tra micro và quyền Micro trong Cài đặt hệ thống |
| Lee tự nghe thấy chính nó | Dùng tai nghe, hoặc bật **Tắt mic khi Lee đang nói** |
| CLI báo chưa dùng được | Chạy lệnh hiện trong Cài đặt, rồi bấm **Kiểm tra lại** |
| Trả lời chậm | Chọn model nhỏ hơn, hoặc dùng Gemini Live |
| Không hiểu tên app | Thử tên tiếng Anh, rồi [báo cho chúng tôi](https://github.com/lee190299/lee-assistant/issues) |

Khi báo lỗi, đọc lại nhật ký và xoá thông tin riêng trước khi dán, vì nhật ký có lời bạn nói. Không dán API key.

## Chưa làm được

- Phân biệt chắc chắn lúc bạn nói với Lee và lúc nói chuyện với người khác. Sau khi được gọi, Lee nghe mọi lời cho tới khi yên lặng 20 giây.
- Ra lệnh từ điện thoại.

## Góp sức

Xem [CONTRIBUTING.md](CONTRIBUTING.md): cách chạy khi sửa code, cấu trúc dự án và các câu nên thử.

## Ghi công và giấy phép

Mã của Lee theo giấy phép [MIT](LICENSE). Lee dùng lại các dự án sau, mỗi dự án giữ giấy phép riêng trong `vendor/`:

- [BUADive](https://github.com/AliSharjeell/BUADive) của Ali Sharjeel (MIT): đọc và điều khiển màn hình, kết nối model
- [TinyASR](https://github.com/dkaraush/tinyasr) (Apache 2.0): nghe tiếng Việt; kèm [Silero VAD](https://github.com/snakers4/silero-vad) (MIT), dữ liệu huấn luyện [YODAS](https://huggingface.co/datasets/espnet/yodas3) (CC BY 3.0)
- [VieNeu-TTS-Rust](https://github.com/vuisme/VieNeu-TTS-Rust) và model [VieNeu-TTS](https://github.com/pnnbao97/VieNeu-TTS) (Apache 2.0): giọng đọc
- Phông [Inter](https://rsms.me/inter/) (SIL OFL 1.1)

Lee là dự án độc lập, không thuộc hay được bảo trợ bởi Apple, Google, OpenAI hay Anthropic.
