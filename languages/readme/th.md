# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · **ไทย** · [Türkçe](tr.md) · [العربية](ar.md)

ใช้ Ruvo CLI เพื่อสร้าง ตรวจสอบ รัน และบิลด์แอปด้วย TypeScript, TSX และ CSS ที่เก็บนี้มีซอร์สโค้ดเวอร์ชัน **0.1.29** ที่เผยแพร่บน npm

## สร้างแอป

- Node.js 22.18 ขึ้นไป (พร้อม npm)
- [rustup](https://rustup.rs) โดย `ruvo dev` และ `ruvo build` จะคอมไพล์ซอร์ส Rust สำหรับคอมพิวเตอร์ของคุณ
- แอป iOS และ macOS ต้องใช้ Mac ที่มี Xcode ส่วนแอป Linux และ Windows ต้องใช้ OS นั้น ๆ

```sh
npm install -g @ruvodev/cli@0.1.29
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

แก้ไขและบันทึก `src/App.tsx` เพื่อดูผล ตั้งค่า `RUVO_NO_UPDATE=1` เพื่อปิดการอัปเดต CLI อัตโนมัติ

## ซอร์สโค้ด

- [cli/](../../cli/) — ตัวเรียกใช้งาน Node.js · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.29)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.29)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — คำสั่ง CLI และแม่แบบแอป

## บิลด์ CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## การซิงค์กับ npm

ระบบตรวจหาเวอร์ชันเสถียรหลังเผยแพร่และในนาทีที่ 17 และ 47 ของทุกชั่วโมง โดยข้ามเวอร์ชันทดลองและเวอร์ชันที่เลิกใช้แล้ว ระบบตรวจสอบเวอร์ชัน ลายเซ็น npm แฮช SHA-512 พาธ และสัญญาอนุญาตโดยไม่เรียกใช้โค้ดในแพ็กเกจ จากนั้นใช้ Gitleaks ค้นหาข้อมูลลับ เมื่อผ่านทุกขั้นตอนแล้วจึงส่งคอมมิตและแท็กพร้อมกัน

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [เอกสาร](https://ruvodev.com)
