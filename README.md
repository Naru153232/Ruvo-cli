# Ruvo CLI

**English** · [日本語](languages/readme/ja.md) · [简体中文](languages/readme/zh-Hans.md) · [繁體中文](languages/readme/zh-Hant.md) · [한국어](languages/readme/ko.md) · [Español](languages/readme/es.md) · [Français](languages/readme/fr.md) · [Deutsch](languages/readme/de.md) · [Português](languages/readme/pt.md) · [Русский](languages/readme/ru.md) · [Italiano](languages/readme/it.md) · [हिन्दी](languages/readme/hi.md) · [Bahasa Indonesia](languages/readme/id.md) · [Tiếng Việt](languages/readme/vi.md) · [ไทย](languages/readme/th.md) · [Türkçe](languages/readme/tr.md) · [العربية](languages/readme/ar.md)

Create, check, run and build [Ruvo](https://ruvodev.com) apps written in TypeScript, TSX and CSS. This repository mirrors the CLI and build sources published on npm as **0.1.25**.

## Create an app

Install Node.js 22.18 or later, npm and [rustup](https://rustup.rs/).

```sh
npm install -g @ruvodev/cli@0.1.25
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Edit `src/App.tsx` and save to see your changes. The npm CLI updates automatically. To stay on a specific version, set `RUVO_NO_UPDATE=1` before running it.

## Explore the source

| Directory | Contents |
| --- | --- |
| [cli/](cli/) | Node.js launcher and package manifest for [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.25) |
| [source/](source/) | Rust workspace and TypeScript SDK from [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.25) |
| [source/crates/ruvo-cli/](source/crates/ruvo-cli/) | CLI implementation, commands and app templates |

## Build the CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

The first build downloads the toolchain and dependencies. See [rust-toolchain.toml](source/rust-toolchain.toml) for the Rust version and targets.

## How releases are synced

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) checks npm after publication and at 17 and 47 minutes past each hour. It imports stable releases through the `latest` tag, skipping prereleases and deprecated versions.

The workflow matches CLI and source versions, verifies npm registry signatures and SHA-512 digests, checks file paths and licenses, and scans for secrets with Gitleaks. It never runs package code. Each version gets a commit and a tag. They are pushed together after all checks pass. If a check fails, the published version stays in place.

[MIT License](LICENSE) · [Documentation](https://ruvodev.com)
