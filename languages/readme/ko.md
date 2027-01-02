# Ruvo CLI

[English](../../README.md) · [日本語](ja.md) · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · **한국어** · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

Ruvo CLI로 TypeScript, TSX, CSS 앱을 만들고 검사하고 실행하고 빌드합니다. 이 저장소에는 npm에 배포한 **0.1.28** 버전의 소스가 있습니다.

## 앱 만들기

- Node.js 22.18 이상(npm 포함)
- [rustup](https://rustup.rs). `ruvo dev`와 `ruvo build`는 컴퓨터에서 Rust 소스를 컴파일합니다.
- iOS와 macOS 앱에는 Xcode가 설치된 Mac이 필요합니다. Linux와 Windows 앱에는 각각 해당 OS가 필요합니다.

```sh
npm install -g @ruvodev/cli@0.1.28
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

변경 사항을 보려면 `src/App.tsx`를 수정하고 저장하세요. CLI 자동 업데이트를 끄려면 `RUVO_NO_UPDATE=1`을 설정하세요.

## 소스 구조

- [cli/](../../cli/) — Node.js 실행 스크립트 · [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.28)
- [source/](../../source/) — Rust · TypeScript SDK · [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.28)
- [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) — CLI 명령과 앱 템플릿

## CLI 빌드

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

[Rust · rust-toolchain.toml](../../source/rust-toolchain.toml)

## npm 동기화

배포 직후와 매시 17분, 47분에 안정 버전을 확인합니다. 시험판과 지원 중단 버전은 제외합니다. 패키지 코드를 실행하지 않고 버전, npm 서명, SHA-512, 경로, 라이선스를 검증하고 Gitleaks로 비밀 정보를 검사합니다. 모든 검사를 통과하면 커밋과 태그를 함께 푸시합니다.

[GitHub Actions](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml) · [MIT](../../LICENSE) · [문서](https://ruvodev.com)
