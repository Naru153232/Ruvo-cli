# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · **Türkçe** · [العربية](ar.md)

Ruvo CLI ile TypeScript, TSX ve CSS kullanarak uygulama oluşturabilir, denetleyebilir, çalıştırabilir ve derleyebilirsiniz. Bu depo npm’de yayımlanan **0.1.28** sürümünün kaynak kodunu içerir.

## Uygulama oluşturun

- Node.js 22.18 veya üstü (npm ile)
- [rustup](https://rustup.rs). `ruvo dev` ve `ruvo build`, Rust kaynaklarını bilgisayarınız için derler.
- iOS ve macOS uygulamaları için Xcode yüklü bir Mac gerekir. Linux ve Windows uygulamaları için ilgili işletim sistemi gerekir.

```sh
npm install -g @ruvodev/cli@0.1.28
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Değişiklikleri görmek için `src/App.tsx` dosyasını düzenleyip kaydedin. Otomatik CLI güncellemelerini kapatmak için `RUVO_NO_UPDATE=1` ayarını kullanın.

## Kaynak kodu

- [cli/](../../cli/) — Node.js başlatıcısı · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.28)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.28)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — CLI komutları ve uygulama şablonları

## CLI’yi derleyin

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## npm ile eşitleme

Her yayından sonra ve her saatin 17. ve 47. dakikalarında kararlı sürümler aranır. Ön sürümler ve kullanımdan kaldırılan sürümler atlanır. Paket kodu çalıştırılmadan sürümler, npm imzaları, SHA-512 özetleri, yollar ve lisanslar denetlenir. Gitleaks gizli bilgileri tarar. Tüm denetimler başarılı olunca commit’ler ve etiketler birlikte gönderilir.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [Belgeler](https://ruvodev.com)
