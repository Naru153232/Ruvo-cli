# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · **Português** · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Use a CLI do Ruvo para criar, verificar, executar e compilar apps com TypeScript, TSX e CSS. Este repositório contém o código da versão **0.1.25** publicada no npm.

## Criar um app

- Node.js 22.18 ou posterior (com npm)
- [rustup](https://rustup.rs). `ruvo dev` e `ruvo build` compilam código-fonte Rust para o seu computador.
- Apps iOS e macOS precisam de um Mac com Xcode. Apps Linux e Windows precisam do respectivo sistema operacional.

```sh
npm install -g @ruvodev/cli@0.1.25
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Edite e salve `src/App.tsx` para ver as mudanças. Defina `RUVO_NO_UPDATE=1` para desativar as atualizações automáticas da CLI.

## Código-fonte

- [cli/](../../cli/) — Inicializador do Node.js · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.25)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.25)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — Comandos e modelos de apps

## Compilar a CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## Sincronização com o npm

Após cada publicação e nos minutos 17 e 47 de cada hora, o fluxo busca versões estáveis e ignora as preliminares e obsoletas. Ele confere versões, assinaturas do npm, hashes SHA-512, caminhos e licenças sem executar o código dos pacotes. O Gitleaks procura segredos. Os commits e as tags são publicados juntos quando todas as verificações passam.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [Docs](https://ruvodev.com)
