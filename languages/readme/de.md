# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · **Deutsch** · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Mit der Ruvo CLI kannst du Apps mit TypeScript, TSX und CSS erstellen, prüfen, ausführen und kompilieren. Dieses Repository enthält den auf npm veröffentlichten Quellcode der Version **0.1.26**.

## Eine App erstellen

- Node.js 22.18 oder neuer (mit npm)
- [rustup](https://rustup.rs). `ruvo dev` und `ruvo build` kompilieren Rust-Quellen für deinen Computer.
- Für iOS- und macOS-Apps brauchst du einen Mac mit Xcode. Für Linux- und Windows-Apps das jeweilige Betriebssystem.

```sh
npm install -g @ruvodev/cli@0.1.26
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Bearbeite und speichere `src/App.tsx`, um die Änderungen zu sehen. Mit `RUVO_NO_UPDATE=1` deaktivierst du automatische CLI-Updates.

## Quellcode

- [cli/](../../cli/) — Node.js-Startskript · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.26)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.26)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — CLI-Befehle und App-Vorlagen

## CLI kompilieren

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## Abgleich mit npm

Nach jeder Veröffentlichung und stündlich zur Minute 17 und 47 sucht der Workflow nach stabilen Versionen. Vorabversionen und als veraltet markierte Versionen werden übersprungen. Der Workflow prüft Versionen, npm-Signaturen, SHA-512-Prüfsummen, Pfade und Lizenzen, ohne Paketcode auszuführen. Gitleaks sucht nach Geheimnissen. Erst nach erfolgreicher Prüfung werden Commits und Tags gemeinsam veröffentlicht.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [Doku](https://ruvodev.com)
