# @ruvodev/cli

The `ruvo` command for Ruvo.

```sh
npm install -g @ruvodev/cli
ruvo init my-app
cd my-app
ruvo dev web
```

Run `ruvo upgrade` to update the CLI, and `ruvo update` to update your app's SDK.

`ruvo init` also installs the dependencies, so you can work offline afterwards. When you run commands such as `dev`, the CLI updates itself automatically if a new version is available. Set `RUVO_NO_UPDATE=1` to turn this off.

The CLI runs on macOS (Apple silicon and Intel), Linux (x64 and arm64) and Windows (x64 and arm64).
Build iOS and macOS apps on a Mac, and Linux and Windows apps on their own operating system.
`ruvo dev` and `ruvo build` use Rust (rustup) to build for your computer. The source they need is installed alongside the CLI as `@ruvodev/source`.

See [ruvodev.com](https://ruvodev.com) for guides.
