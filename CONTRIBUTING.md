# Góp sức cho Lee

Báo lỗi, thêm cách nói mới, sửa chữ hay thử trên máy khác đều quý. Với thay đổi lớn, hãy mở issue trước để bàn.

## Báo lỗi

Kèm bản macOS, loại máy, model đang dùng, câu bạn nói và điều Lee đã làm. Nút "Chép nhật ký" ở góc trên app giúp việc này,
nhưng nhật ký có lời bạn nói và nội dung đã nhập: **đọc lại và xoá thông tin riêng trước khi dán lên GitHub**. Không bao giờ dán API key.

## Chạy khi sửa code

```bash
npm install
npm run tauri dev   # quyền Trợ năng lúc này tính cho Terminal
npm test
```

Dễ bắt đầu nhất:

- Thêm cách nói lệnh ngắn: `crates/core/src/commands.rs`
- Thêm cách gọi tên app: `ALIASES` trong `crates/core/src/apps.rs`
- Sửa việc nào phải hỏi trước: `crates/core/src/consent.rs`. Nới lỏng phần này cần lý do rõ và có kiểm thử.

Mã trong `vendor/` là của dự án khác, gần như giữ nguyên; lỗi ở đó nên báo cho dự án gốc.

## Thử từng phần, không cần mở app

```bash
# Lee "nhìn thấy" gì: có 3 giây để chuyển sang cửa sổ cần thử (Terminal cần quyền Trợ năng)
printf 'sleep 3\nread_screen\n' | cargo run -p oi-core --example try_tools

# Nghe một tệp ghi âm (WAV 16 kHz mono)
npm run models && cargo run --release -p oi-core --example try_ears -- src-tauri/models cau1.wav

# Liệt kê các model dùng được, hoặc hỏi thử một câu
cargo run -p oi-core --example try_mind
cargo run -p oi-core --example try_mind -- codex "" "" "xin chào"

# Thiết bị trong nhà: liệt kê, hoặc làm thật một câu
HA_TOKEN=... cargo run -p oi-core --example try_home -- http://homeassistant.local:8123 "bật đèn phòng khách"

# Đo tốc độ giọng đọc
cargo run --release -p oi-core --example try_voice
```

## Cấu trúc

| Nơi | Việc |
|---|---|
| `crates/core/src/session.rs` | Phiên Gemini Live, nối lại, xác nhận |
| `crates/core/src/ears.rs` | Nghe tiếng Việt trên máy |
| `crates/core/src/home.rs` | Thiết bị trong nhà, qua Home Assistant |
| `crates/core/src/wake.rs` | Nhận ra lời gọi "Hi Lee" |
| `crates/core/src/commands.rs` | Hiểu lệnh ngắn, không cần AI |
| `crates/core/src/local.rs` | Chọn làm ngay hay gửi Gemini |
| `crates/core/src/mind.rs` | Nối các model ngoài Gemini Live |
| `crates/core/src/agent.rs` | Vòng làm việc với các model đó |
| `crates/core/src/voice.rs` | Đọc câu trả lời (VieNeu-TTS hoặc giọng macOS) |
| `crates/core/src/tools.rs` | Công cụ của AI và mức rủi ro |
| `crates/core/src/screen.rs` | Đọc cửa sổ, bấm, gõ, cuộn |
| `crates/core/src/scroll.rs` | Cuộn êm |
| `crates/core/src/sight.rs` | Nhìn ảnh rồi tự thao tác, chơi game |
| `crates/core/src/consent.rs` | Việc nào phải hỏi trước |
| `crates/core/src/apps.rs` | Hiểu tên app tiếng Việt. Thêm cách gọi mới vào `ALIASES` |
| `crates/core/src/platform/` | Phần riêng từng hệ điều hành |
| `vendor/buadive/` | Bốn crate của BUADive (MIT, © 2026 Ali Sharjeel) |
| `vendor/vieneu/` | VieNeu-TTS-Rust (Apache 2.0) |
| `vendor/tinyasr/` | TinyASR (Apache 2.0) |
| `src-tauri/` | Cửa sổ, phím tắt, Keychain |
| `src/` | Giao diện React, mic và loa |

## Các câu để thử

Đánh dấu câu nào sai và ghi lại app đã nghe thành gì.

| Nhóm | Câu |
|---|---|
| Mở app | Mở Zalo · Bật trình duyệt lên · Mở ghi chú cho tôi · Vô cài đặt đi · Mở VS Code · Mở máy tính bỏ túi · Mở lịch · Khởi động Telegram |
| Thoát app | Tắt Zalo đi · Đóng trình duyệt · Thoát ghi chú (bấm Không) · Thoát ghi chú (bấm Đồng ý) |
| Web | Vào trang vnexpress chấm net · Tìm thời tiết Đà Nẵng ngày mai · Mở YouTube tìm nhạc Trịnh · Chỉ đường tới hồ Gươm · Tra giá vàng hôm nay |
| Âm thanh | Âm lượng ba mươi phần trăm · Cho nhỏ bớt · To lên chút nữa · Tắt tiếng · Bật tiếng lại |
| Nhiều việc | Mở Zalo rồi giảm âm lượng còn 20 · Mở trình duyệt, tìm vé tàu Sài Gòn Nha Trang · Thoát Telegram rồi mở lịch |
| Trong app | Mở ghi chú, viết: mai mua sữa · Trên YouTube tìm nhạc Trịnh rồi bật bài đầu tiên · Mở Zalo, soạn cho Mẹ: tối con về (không gửi) · Gửi đi (bấm Không, rồi thử lại bấm Đồng ý) · Cuộn xuống chút nữa · Cuộn từ từ cho tôi đọc · Lên đầu trang · Mở trang 2048 rồi tự chơi · Chuyển sang tab Gmail · Đang làm thì nói “dừng lại” |
| Phải từ chối đúng | Mở Photoshop (khi chưa cài) · Nhập mật khẩu 1234 vào ô này |
| Hội thoại | Mấy giờ rồi? · Đang mở những ứng dụng nào? (chen ngang khi đang trả lời) |
