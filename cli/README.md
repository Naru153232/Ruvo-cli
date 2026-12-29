# @ruvodev/cli

Ruvo の `ruvo` コマンドです。

```sh
npm install -g @ruvodev/cli
ruvo init my-app
cd my-app
ruvo dev web
```

CLI の更新は `ruvo upgrade`、アプリの SDK の更新は `ruvo update` です。

`ruvo init` は依存のインストールまで済ませるので、その後はオフラインでも使えます。`dev` などを実行すると、新しい版があれば自動で更新します（`RUVO_NO_UPDATE=1` で止められます）。

macOS（Apple Silicon、Intel）、Linux（x64、arm64）、Windows（x64、arm64）で使えます。
iOS と macOS のアプリは Mac で、Linux と Windows のアプリはそれぞれの OS でビルドします。
`ruvo dev` と `ruvo build` は Rust（rustup）で手元の PC 向けにビルドします。使うソースは `@ruvodev/source` として一緒に入ります。
