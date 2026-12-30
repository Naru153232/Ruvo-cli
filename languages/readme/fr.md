# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · **Français** · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Ruvo CLI permet de créer, de vérifier, d’exécuter et de compiler des applications avec TypeScript, TSX et CSS. Ce dépôt contient les sources de la version **0.1.25** publiée sur npm.

## Créer une application

- Node.js 22.18 ou version ultérieure (avec npm)
- [rustup](https://rustup.rs). `ruvo dev` et `ruvo build` compilent des sources Rust pour votre ordinateur.
- Les applications iOS et macOS nécessitent un Mac avec Xcode. Les applications Linux et Windows nécessitent le système d'exploitation correspondant.

```sh
npm install -g @ruvodev/cli@0.1.25
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Modifiez et enregistrez `src/App.tsx` pour voir vos changements. Définissez `RUVO_NO_UPDATE=1` pour désactiver les mises à jour automatiques de la CLI.

## Code source

- [cli/](../../cli/) — Lanceur Node.js · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.25)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.25)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — Commandes et modèles d’application

## Compiler la CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## Synchronisation avec npm

Après chaque publication et à la 17ᵉ et à la 47ᵉ minute de chaque heure, le processus recherche les versions stables en excluant les préversions et les versions obsolètes. Il vérifie les versions, les signatures npm, les empreintes SHA-512, les chemins et les licences sans exécuter le code des paquets. Gitleaks détecte les secrets. Les commits et les tags sont publiés ensemble si tous les contrôles réussissent.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [Docs](https://ruvodev.com)
