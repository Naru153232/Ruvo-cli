# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · **हिन्दी** · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Ruvo CLI से TypeScript, TSX और CSS में ऐप बनाएँ, जाँचें, चलाएँ और बिल्ड करें। इस रिपॉज़िटरी में npm पर प्रकाशित संस्करण **0.1.28** का सोर्स कोड है।

## ऐप बनाएँ

- Node.js 22.18 या बाद का संस्करण (npm के साथ)
- [rustup](https://rustup.rs)। `ruvo dev` और `ruvo build` आपके कंप्यूटर के लिए Rust सोर्स कंपाइल करते हैं।
- iOS और macOS ऐप्स के लिए Xcode वाला Mac चाहिए। Linux और Windows ऐप्स के लिए संबंधित OS चाहिए।

```sh
npm install -g @ruvodev/cli@0.1.28
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

`src/App.tsx` में बदलाव करके फ़ाइल सहेजें और नतीजा देखें। CLI के अपने आप अपडेट होने की सुविधा बंद करने के लिए `RUVO_NO_UPDATE=1` सेट करें।

## सोर्स कोड

- [cli/](../../cli/) — Node.js लॉन्चर · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.28)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.28)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — CLI कमांड और ऐप टेम्पलेट

## CLI बिल्ड करें

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## npm के साथ सिंक

प्रकाशन के बाद और हर घंटे के 17वें और 47वें मिनट पर स्थिर संस्करणों की जाँच होती है। शुरुआती और अप्रचलित संस्करण छोड़ दिए जाते हैं। पैकेज का कोड चलाए बिना संस्करण, npm हस्ताक्षर, SHA-512 हैश, पाथ और लाइसेंस की जाँच होती है। Gitleaks गोपनीय जानकारी खोजता है। सभी जाँच सफल होने पर कमिट और टैग एक साथ प्रकाशित होते हैं।

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [दस्तावेज़](https://ruvodev.com)
