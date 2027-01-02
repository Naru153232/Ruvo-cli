# Ruvo CLI

[English](../../README.md) · **日本語** · [简体中文](zh-Hans.md) · [繁體中文](zh-Hant.md) · [한국어](ko.md) · [Español](es.md) · [Français](fr.md) · [Deutsch](de.md) · [Português](pt.md) · [Русский](ru.md) · [Italiano](it.md) · [हिन्दी](hi.md) · [Bahasa Indonesia](id.md) · [Tiếng Việt](vi.md) · [ไทย](th.md) · [Türkçe](tr.md) · [العربية](ar.md)

TypeScript、TSX、CSSでアプリを作るための [Ruvo](https://ruvodev.com) のコマンドラインツールです。プロジェクトの作成、開発サーバーの起動、型検査、ビルドを `ruvo` コマンドで行えます。

このリポジトリは、npmで配布した **0.1.26** のソースを収録しています。開発中の変更は含みません。

## アプリを作る

Node.js 22.18 以上、npm、[rustup](https://rustup.rs/) を用意してください。

```sh
npm install -g @ruvodev/cli@0.1.26
ruvo init my-app
cd my-app
ruvo check
ruvo dev web
```

`src/App.tsx` を編集すると、開発中の画面に変更が反映されます。npm版は新しい版があれば自動更新します。特定の版で動作を確認するには、実行前に環境変数 `RUVO_NO_UPDATE=1` を設定してください。

## ソースを読む

| ディレクトリ | 内容 |
| --- | --- |
| [cli/](../../cli/) | [@ruvodev/cli](https://www.npmjs.com/package/@ruvodev/cli/v/0.1.26) のNode.js起動スクリプトとパッケージ定義 |
| [source/](../../source/) | [@ruvodev/source](https://www.npmjs.com/package/@ruvodev/source/v/0.1.26) のRustワークスペースとTypeScript SDK |
| [source/crates/ruvo-cli/](../../source/crates/ruvo-cli/) | CLI本体、各コマンドの処理、アプリの雛形 |

## npmとの同期

[同期の実行履歴](https://github.com/Naru153232/Ruvo-cli/actions/workflows/sync-npm.yml)で更新状況を確認できます。公開後の通知に加えて、毎時17分と47分にnpmを確認します。対象は `@ruvodev/cli` の `latest` までの新しい安定版です。プレリリースと非推奨の版は除きます。

同じ版のCLIとソースについて、npmのレジストリ署名、SHA-512、ファイル構成、ライセンスを照合し、Gitleaksで秘密情報を検査します。パッケージのコードは同期中に実行しません。検査に通った版ごとにコミットとタグを作り、まとめて反映します。検査が失敗した場合は直前の公開状態が維持されます。

## CLIをビルドする

```sh
git clone https://github.com/Naru153232/Ruvo-cli.git
cd Ruvo-cli/source
cargo build --locked -p ruvo-cli
cargo run --locked -p ruvo-cli -- --version
cargo test --locked -p ruvo-cli
```

Rustのバージョンと対象環境は [rust-toolchain.toml](../../source/rust-toolchain.toml) に記載しています。初回のビルドではツールチェーンと依存パッケージをダウンロードします。

[MIT License](../../LICENSE) · [ドキュメント](https://ruvodev.com)
