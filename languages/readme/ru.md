# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · **Русский** · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Ruvo CLI позволяет создавать, проверять, запускать и собирать приложения на TypeScript, TSX и CSS. В этом репозитории хранится исходный код версии **0.1.26**, опубликованной в npm.

## Создание приложения

- Node.js 22.18 или новее (с npm)
- [rustup](https://rustup.rs). `ruvo dev` и `ruvo build` компилируют исходники на Rust для вашего компьютера.
- Для приложений iOS и macOS нужен Mac с Xcode. Для приложений Linux и Windows нужна соответствующая ОС.

```sh
npm install -g @ruvodev/cli@0.1.26
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Измените и сохраните `src/App.tsx`, чтобы увидеть результат. Чтобы отключить автоматическое обновление CLI, задайте `RUVO_NO_UPDATE=1`.

## Исходный код

- [cli/](../../cli/) — Скрипт запуска Node.js · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.26)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.26)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — Команды CLI и шаблоны приложений

## Сборка CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## Синхронизация с npm

После публикации и на 17-й и 47-й минутах каждого часа проверяются стабильные версии. Предварительные и устаревшие версии пропускаются. Без запуска кода пакетов проверяются версии, подписи npm, хеши SHA-512, пути и лицензии. Gitleaks ищет секреты. Коммиты и теги публикуются вместе после успешного завершения всех проверок.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [Документация](https://ruvodev.com)
