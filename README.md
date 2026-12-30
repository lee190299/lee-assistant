# Ơi: trợ lý giọng nói tiếng Việt

Bản 0.2: nói một câu, Ơi mở app, đọc các nút trên cửa sổ, rồi bấm, gõ, cuộn, chờ và trả lời bằng giọng.
macOS là nền tảng chính. Mã cho Windows đã có nhưng chưa chạy thử trên máy Windows.

## Chạy trên Mac (macOS 14 trở lên)

Cần Node 22+, Rust 1.92+ và Xcode Command Line Tools:

```bash
xcode-select --install                                            # bỏ qua nếu đã có
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh    # hoặc: rustup update
```

Trong thư mục dự án:

```bash
npm install
npm run mac
```

Finder mở ra `Oi.app`. Kéo vào Applications rồi mở. Lần đầu:

1. Dán API key Gemini vào màn hình Cài đặt (tạo tại aistudio.google.com).
2. Bấm nút tròn hoặc ⌥⇧Space, rồi cho phép dùng Micro.
3. Cài đặt hệ thống → Quyền riêng tư & Bảo mật → **Trợ năng** → bật Oi, rồi thoát hẳn và mở lại app.
   Không có quyền này thì Ơi vẫn mở app và web được, nhưng không bấm hay gõ được.

Mac mini không có micro sẵn: cần micro ngoài, webcam hoặc tai nghe.

**Build lại nhiều lần?** App không có chữ ký cố định nên macOS coi mỗi bản build là app mới: phải xoá Oi khỏi
danh sách Trợ năng rồi thêm lại. Nếu máy có chứng chỉ Apple Development, dùng nó để giữ quyền:

```bash
security find-identity -v -p codesigning
APPLE_SIGNING_IDENTITY="Apple Development: ..." npm run mac
```

Khi sửa code: `npm run tauri dev` (quyền Micro lúc này tính cho Terminal). Kiểm thử: `npm test`.

## Cách dừng

Nói “dừng lại” để bỏ việc đang làm. Dừng hẳn bằng ⌥⇧Space, Esc, nút tròn, hoặc đóng cửa sổ. App cũng tự ngắt mic sau 60 giây im lặng.

## Khi nào Ơi hỏi trước

- Nút gửi, xoá, mua, thanh toán, chuyển tiền, đăng, xác nhận, gọi... (tiếng Việt và tiếng Anh), và nút không có tên.
- Phím Enter ở mọi nơi trừ ô tìm kiếm và thanh địa chỉ, vì Enter có thể gửi tin hoặc chạy lệnh.
- Phím tắt lạ, như đóng cửa sổ hoặc xoá. Thoát ứng dụng.

Ô mật khẩu và app quản lý mật khẩu bị chặn hoàn toàn. Sửa danh sách trong `crates/core/src/consent.rs`.

## Thử công cụ không cần Gemini

```bash
printf 'sleep 3\nread_screen\n' | cargo run -p oi-core --example try_tools
```

Trong 3 giây hãy chuyển sang cửa sổ cần thử. Cách này cho biết Ơi "nhìn thấy" gì (Terminal cần quyền Trợ năng).

## Cấu trúc

| Nơi | Việc |
|---|---|
| `crates/core/src/session.rs` | Phiên Gemini Live, nối lại, xác nhận |
| `crates/core/src/tools.rs` | Công cụ của AI và mức rủi ro |
| `crates/core/src/screen.rs` | Đọc cửa sổ, bấm, gõ, cuộn |
| `crates/core/src/consent.rs` | Việc nào phải hỏi trước |
| `crates/core/src/apps.rs` | Hiểu tên app tiếng Việt. Thêm cách gọi mới vào `ALIASES` |
| `crates/core/src/platform/` | Phần riêng từng hệ điều hành |
| `vendor/buadive/` | Ba crate của BUADive (MIT, © 2026 Ali Sharjeel) |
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
| Trong app | Mở ghi chú, viết: mai mua sữa · Trên YouTube tìm nhạc Trịnh rồi bật bài đầu tiên · Mở Zalo, soạn cho Mẹ: tối con về (không gửi) · Gửi đi (bấm Không, rồi thử lại bấm Đồng ý) · Cuộn xuống chút nữa · Chuyển sang tab Gmail · Đang làm thì nói “dừng lại” |
| Phải từ chối đúng | Mở Photoshop (khi chưa cài) · Nhập mật khẩu 1234 vào ô này |
| Hội thoại | Mấy giờ rồi? · Đang mở những ứng dụng nào? (chen ngang khi đang trả lời) |
