# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · **العربية**

استخدم Ruvo CLI لإنشاء تطبيقات باستخدام TypeScript وTSX وCSS وفحصها وتشغيلها وبنائها. يحتوي هذا المستودع على الشيفرة المصدرية للإصدار **0.1.24** المنشور على npm.

## إنشاء تطبيق

- Node.js 22.18 أو أحدث (مع npm)
- [rustup](https://rustup.rs). يقوم `ruvo dev` و`ruvo build` بتصريف مصادر Rust لحاسوبك.
- تطبيقات iOS وmacOS تحتاج إلى جهاز Mac مع Xcode. وتطبيقات Linux وWindows تحتاج إلى نظام التشغيل المقابل.

```sh
npm install -g @ruvodev/cli@0.1.24
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

عدّل ملف `src/App.tsx` واحفظه لرؤية التغييرات. لتعطيل التحديث التلقائي لأداة CLI اضبط `RUVO_NO_UPDATE=1`.

## الشيفرة المصدرية

- [cli/](../../cli/) — مشغّل Node.js · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.24)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.24)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — أوامر CLI وقوالب التطبيقات

## بناء أداة CLI

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## المزامنة مع npm

تُفحص الإصدارات المستقرة بعد النشر وفي الدقيقتين 17 و47 من كل ساعة، مع تخطي الإصدارات التجريبية والمهجورة. يتحقق سير العمل من الإصدارات وتوقيعات npm وبصمات SHA-512 والمسارات والتراخيص دون تشغيل شيفرة الحزم. يفحص Gitleaks الملفات بحثًا عن بيانات سرية. تُنشر التغييرات والوسوم معًا بعد نجاح جميع الفحوص.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [الوثائق](https://ruvodev.com)
