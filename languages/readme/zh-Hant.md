# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · **繁體中文** · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

使用 Ruvo CLI 建立、檢查、執行及建置 TypeScript、TSX 和 CSS 應用程式。此儲存庫收錄了 npm 上發布的 **0.1.30** 版原始碼。

## 建立應用程式

- Node.js 22.18 以上版本（含 npm）
- [rustup](https://rustup.rs)。`ruvo dev` 與 `ruvo build` 會在你的電腦上編譯 Rust 原始碼。
- iOS 與 macOS 應用程式需要安裝 Xcode 的 Mac。Linux 與 Windows 應用程式需要各自對應的作業系統。

```sh
npm install -g @ruvodev/cli@0.1.30
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

儲存對 `src/App.tsx` 的修改即可預覽結果。設定 `RUVO_NO_UPDATE=1` 可關閉 CLI 自動更新。

## 原始碼目錄

- [cli/](../../cli/) — Node.js 啟動指令碼 · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.30)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.30)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — CLI 指令與應用程式範本

## 建置 CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## 與 npm 同步

發布後及每小時的第 17 和 47 分鐘檢查穩定版，略過預覽版和已棄用的版本。工作流程會核對版本、npm 簽章、SHA-512、路徑與授權條款，並使用 Gitleaks 檢查機密資訊。同步時不會執行套件內的程式碼。所有檢查通過後才會一併推送提交與標籤。

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [文件](https://ruvodev.com)
