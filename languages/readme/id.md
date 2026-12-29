# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · **Bahasa Indonesia** · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Gunakan Ruvo CLI untuk membuat, memeriksa, menjalankan, dan membangun aplikasi dengan TypeScript, TSX, dan CSS. Repositori ini memuat kode sumber versi **0.1.23** yang diterbitkan di npm.

## Membuat aplikasi

- Node.js 22.18 atau lebih baru (beserta npm)
- [rustup](https://rustup.rs). `ruvo dev` dan `ruvo build` mengompilasi sumber Rust untuk komputer Anda.
- Aplikasi iOS dan macOS memerlukan Mac dengan Xcode. Aplikasi Linux dan Windows memerlukan OS masing-masing.

```sh
npm install -g @ruvodev/cli@0.1.23
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

Ubah dan simpan `src/App.tsx` untuk melihat hasilnya. Atur `RUVO_NO_UPDATE=1` untuk mematikan pembaruan otomatis CLI.

## Kode sumber

- [cli/](../../cli/) — Peluncur Node.js · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.23)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.23)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — Perintah CLI dan templat aplikasi

## Membangun CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## Sinkronisasi dengan npm

Setelah publikasi dan setiap jam pada menit ke-17 dan ke-47, alur kerja mencari versi stabil serta melewati versi prarilis dan usang. Versi, tanda tangan npm, hash SHA-512, jalur, dan lisensi diperiksa tanpa menjalankan kode paket. Gitleaks memindai informasi rahasia. Commit dan tag diterbitkan bersama jika semua pemeriksaan berhasil.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [Dokumentasi](https://ruvodev.com)
