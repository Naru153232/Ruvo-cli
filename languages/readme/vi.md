# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · **Tiếng Việt** · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Dùng Ruvo CLI để tạo, kiểm tra, chạy và biên dịch ứng dụng bằng TypeScript, TSX và CSS. Kho này chứa mã nguồn phiên bản **0.1.30** đã phát hành trên npm.

## Tạo ứng dụng

- Node.js 22.18 trở lên (kèm npm)
- [rustup](https://rustup.rs). `ruvo dev` và `ruvo build` biên dịch mã nguồn Rust cho máy tính của bạn.
- Ứng dụng iOS và macOS cần máy Mac có Xcode. Ứng dụng Linux và Windows cần hệ điều hành tương ứng.

```sh
npm install -g @ruvodev/cli@0.1.30
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Chỉnh sửa và lưu `src/App.tsx` để xem thay đổi. Đặt `RUVO_NO_UPDATE=1` để tắt tính năng tự động cập nhật CLI.

## Mã nguồn

- [cli/](../../cli/) — Trình khởi chạy Node.js · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.30)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.30)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — Lệnh CLI và mẫu ứng dụng

## Biên dịch CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## Đồng bộ với npm

Sau mỗi lần phát hành và vào phút thứ 17 và 47 mỗi giờ, quy trình tìm các bản ổn định, bỏ qua bản thử nghiệm và bản đã lỗi thời. Quy trình kiểm tra phiên bản, chữ ký npm, mã băm SHA-512, đường dẫn và giấy phép mà không chạy mã của gói. Gitleaks tìm thông tin bí mật. Các commit và thẻ được đẩy cùng lúc khi mọi kiểm tra đều đạt.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [Tài liệu](https://ruvodev.com)
