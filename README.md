# Lee: trợ lý giọng nói tiếng Việt

Bản 0.3: nói một câu, Lee mở app, đọc các nút trên cửa sổ, rồi bấm, gõ, cuộn, chờ và trả lời bằng giọng.
Với game và app tự vẽ giao diện, Lee nhìn ảnh cửa sổ rồi tự thao tác.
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

Lệnh này build, chép `Lee.app` vào Applications rồi mở lên. Lần đầu:

1. Dán API key Gemini vào màn hình Cài đặt (tạo tại aistudio.google.com).
2. Cũng ở Cài đặt, cấp hai quyền rồi bấm "Mở lại Lee":
   - **Trợ năng**: để bấm, gõ, cuộn trong app khác.
     Từ macOS 27.3, Apple bỏ hộp thoại xin quyền này và đổi tên trang thành "System & App Protection Override":
     bấm **+**, chọn Lee, rồi chọn "Override System Protections". App có nút mở đúng trang.
   - **Ghi màn hình**: để nhìn và tự chơi game.
3. Bấm nút tròn hoặc ⌥⇧Space, cho phép dùng Micro.

Mac mini không có micro sẵn: cần micro ngoài, webcam hoặc tai nghe.

**Đã bật quyền mà vẫn báo thiếu?** macOS gắn quyền với đúng một bản build. Bấm "Đã thêm mà vẫn báo thiếu?" trong
Cài đặt để xoá quyền cũ và xin lại. Nếu máy có chứng chỉ Apple Development (có Xcode đăng nhập Apple ID), `npm run mac`
tự dùng nó để ký và quyền được giữ nguyên qua các lần build.

**Lệnh nào sai?** Bấm "Chép nhật ký" ở góc trên app rồi dán vào chỗ báo lỗi. Nhật ký có lời nói, tên việc đã làm và nội dung đã nhập.

Khi sửa code: `npm run tauri dev` (quyền lúc này tính cho Terminal). Kiểm thử: `npm test`.

## Cách dừng

Nói “dừng lại” để bỏ việc đang làm. Dừng hẳn bằng ⌥⇧Space, Esc, nút tròn, hoặc đóng cửa sổ. App cũng tự ngắt mic sau 60 giây im lặng.

## Khi nào Lee hỏi trước

- Nút gửi, xoá, mua, thanh toán, chuyển tiền, đăng, xác nhận, gọi... (tiếng Việt và tiếng Anh), và nút không có tên.
- Phím Enter ở mọi nơi trừ ô tìm kiếm và thanh địa chỉ, vì Enter có thể gửi tin hoặc chạy lệnh.
- Phím xoá ngoài ô nhập chữ, đóng cửa sổ, phím tắt lạ. Thoát ứng dụng.

Phím đơn như `f`, `k`, `m`, phím cách và các phím tắt quen thuộc thì làm luôn (trừ trong Terminal).

Ô mật khẩu và app quản lý mật khẩu bị chặn hoàn toàn. Sửa danh sách trong `crates/core/src/consent.rs`.

## Tự chơi game

Mở sẵn game rồi nói, ví dụ "tự chơi ván này, dồn ô lớn vào góc". Lee hỏi một lần, thu nhỏ vào góc, rồi lặp: chụp cửa sổ,
hỏi model nhìn ảnh, thao tác. Nói "dừng chơi" hoặc bấm ⌥⇧Space để dừng.

- Mỗi nước mất khoảng một đến vài giây, nên hợp với 2048, cờ, xếp bài, câu đố, game bấm chọn. Game bắn súng, đua xe thì không kịp.
- Chỉ dùng phím mũi tên, chữ, số, cách, Enter, Esc; chỉ bấm trong cửa sổ đã duyệt. Gặp nút mua, gửi, xác nhận thì dừng và nhường bạn.
- Đừng dùng cho game online có xếp hạng: nhiều game cấm công cụ tự chơi và khoá tài khoản.
- Gọi Gemini liên tục, key miễn phí có thể hết lượt giữa ván. Đổi model trong Cài đặt.

## Thử công cụ không cần Gemini

```bash
printf 'sleep 3\nread_screen\n' | cargo run -p oi-core --example try_tools
```

Trong 3 giây hãy chuyển sang cửa sổ cần thử. Cách này cho biết Lee "nhìn thấy" gì (Terminal cần quyền Trợ năng).

## Cấu trúc

| Nơi | Việc |
|---|---|
| `crates/core/src/session.rs` | Phiên Gemini Live, nối lại, xác nhận |
| `crates/core/src/tools.rs` | Công cụ của AI và mức rủi ro |
| `crates/core/src/screen.rs` | Đọc cửa sổ, bấm, gõ, cuộn |
| `crates/core/src/scroll.rs` | Cuộn êm |
| `crates/core/src/sight.rs` | Nhìn ảnh rồi tự thao tác, chơi game |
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
| Trong app | Mở ghi chú, viết: mai mua sữa · Trên YouTube tìm nhạc Trịnh rồi bật bài đầu tiên · Mở Zalo, soạn cho Mẹ: tối con về (không gửi) · Gửi đi (bấm Không, rồi thử lại bấm Đồng ý) · Cuộn xuống chút nữa · Cuộn từ từ cho tôi đọc · Lên đầu trang · Mở trang 2048 rồi tự chơi · Chuyển sang tab Gmail · Đang làm thì nói “dừng lại” |
| Phải từ chối đúng | Mở Photoshop (khi chưa cài) · Nhập mật khẩu 1234 vào ô này |
| Hội thoại | Mấy giờ rồi? · Đang mở những ứng dụng nào? (chen ngang khi đang trả lời) |
