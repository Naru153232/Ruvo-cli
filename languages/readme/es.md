# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · **Español** · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Usa Ruvo CLI para crear, comprobar, ejecutar y compilar aplicaciones con TypeScript, TSX y CSS. Este repositorio contiene el código de la versión **0.1.30** publicada en npm.

## Crear una app

- Node.js 22.18 o posterior (con npm)
- [rustup](https://rustup.rs). `ruvo dev` y `ruvo build` compilan fuentes de Rust para tu ordenador.
- Las apps de iOS y macOS necesitan un Mac con Xcode. Las apps de Linux y Windows necesitan su sistema operativo respectivo.

```sh
npm install -g @ruvodev/cli@0.1.30
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Edita y guarda `src/App.tsx` para ver los cambios. Define `RUVO_NO_UPDATE=1` para desactivar las actualizaciones automáticas de la CLI.

## Código fuente

- [cli/](../../cli/) — Lanzador de Node.js · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.30)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.30)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — Comandos y plantillas de aplicaciones

## Compilar la CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## Sincronización con npm

Tras cada publicación y en los minutos 17 y 47 de cada hora se buscan versiones estables. Se omiten las preliminares y las obsoletas. Sin ejecutar el código de los paquetes, se comprueban las versiones, las firmas de npm, SHA-512, las rutas y las licencias. Gitleaks busca secretos. Los commits y las etiquetas se publican juntos si pasan todas las comprobaciones.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [Docs](https://ruvodev.com)
