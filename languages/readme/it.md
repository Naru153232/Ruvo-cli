# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · **Italiano** · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Con Ruvo CLI puoi creare, verificare, eseguire e compilare app con TypeScript, TSX e CSS. Questo repository contiene i sorgenti della versione **0.1.23** pubblicata su npm.

## Creare un’app

- Node.js 22.18 o successivo (con npm)
- [rustup](https://rustup.rs). `ruvo dev` e `ruvo build` compilano i sorgenti Rust per il tuo computer.
- Le app iOS e macOS richiedono un Mac con Xcode. Le app Linux e Windows richiedono il rispettivo OS.

```sh
npm install -g @ruvodev/cli@0.1.23
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Modifica e salva `src/App.tsx` per vedere i cambiamenti. Imposta `RUVO_NO_UPDATE=1` per disattivare gli aggiornamenti automatici della CLI.

## Codice sorgente

- [cli/](../../cli/) — Script di avvio Node.js · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.23)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.23)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — Comandi della CLI e modelli di app

## Compilare la CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## Sincronizzazione con npm

Dopo ogni pubblicazione e ai minuti 17 e 47 di ogni ora si cercano le versioni stabili, escludendo quelle preliminari e obsolete. Il flusso controlla versioni, firme npm, hash SHA-512, percorsi e licenze senza eseguire il codice dei pacchetti. Gitleaks cerca eventuali segreti. Commit e tag vengono pubblicati insieme solo se tutti i controlli hanno esito positivo.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [Docs](https://ruvodev.com)
