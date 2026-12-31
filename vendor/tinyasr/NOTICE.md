# TinyASR

Mã trong `src/` và `include/` chép nguyên từ https://github.com/dkaraush/tinyasr,
commit c2e03f26442ab2e4b9e14c3919a85eede2f86d84, giấy phép Apache 2.0 (xem `LICENSE`).
Hai chỗ đã sửa: `Cargo.toml` đổi `crate-type` thành `rlib`; `src/session.rs` thêm hàm `Session::quiet`.

Gói tiếng Việt `vi.tzf.gz` (Apache 2.0) được huấn luyện chủ yếu bằng YODAS v3 của ESPnet
(https://huggingface.co/datasets/espnet/yodas3, CC BY 3.0).
`silero_vad.onnx.gz` là Silero VAD (https://github.com/snakers4/silero-vad, giấy phép MIT, © Silero Team).
Hai tệp này do `scripts/fetch-models.mjs` tải về lúc build và nằm trong app.
