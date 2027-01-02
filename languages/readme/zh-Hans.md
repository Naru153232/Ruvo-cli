# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · **简体中文** · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

使用 Ruvo CLI 创建、检查、运行和构建 TypeScript、TSX 和 CSS 应用。此仓库收录了 npm 上发布的 **0.1.28** 版源码。

## 创建应用

- Node.js 22.18 或更高版本（附带 npm）
- [rustup](https://rustup.rs)。`ruvo dev` 和 `ruvo build` 会为你的电脑编译 Rust 源代码。
- iOS 和 macOS 应用需要装有 Xcode 的 Mac。Linux 和 Windows 应用需要相应的操作系统。

```sh
npm install -g @ruvodev/cli@0.1.28
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

保存对 `src/App.tsx` 的修改即可预览效果。设置 `RUVO_NO_UPDATE=1` 可关闭 CLI 自动更新。

## 源码目录

- [cli/](../../cli/) — Node.js 启动脚本 · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.28)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.28)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — CLI 命令和应用模板

## 构建 CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## 与 npm 同步

发布后及每小时的第 17 和 47 分钟检查稳定版，跳过预发布版和已弃用的版本。工作流会核对版本、npm 签名、SHA-512、路径和许可证，并用 Gitleaks 检查敏感信息。同步时不会运行包内代码。所有检查通过后才会一起推送提交和标签。

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [文档](https://ruvodev.com)
