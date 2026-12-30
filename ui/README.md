# Shared Desktop UI

This frontend supplies the application components and their browser sandbox. The Tauri client connects these components to the resident Rust owners. Sandbox fixtures do not capture the screen or write media.

## Run the sandbox

Use the Node version in the repository tool catalog. Install the locked dependencies once:

```bash
tooling/qa/installers/install-script-tools.sh
source tooling/qa/runtime/script-tools-env.sh
script_tools_env "$PWD" --require-node
node ui/node_modules/playwright-core/cli.js install chromium webkit
```

Start the browser sandbox:

```bash
npm --prefix ui run sandbox
```

Open [the sandbox](http://127.0.0.1:5173/sandbox). Styling changes use Vite hot reload. They do not compile Rust or build an installer.

Open `/result?keyboard=cmd` to try Command shortcuts. Open `/settings?keyboard=super` to see Super labels. These options apply only to browser fixtures.

## Check the frontend

```bash
npm --prefix ui test
npm --prefix ui run build
npm --prefix ui run test:browser
```

Checkpoint and CI run the frontend build, contract tests, and the same scenarios in Chromium and WebKit. Use the browser revisions from the locked Playwright dependency. A failure in either engine fails the check. See `.tmp/qa/ui-browser/chromium/` and `.tmp/qa/ui-browser/webkit/` for screenshots and `result.json`.

The shared components live in `src/components/`. `src/client/` owns the typed bridge and response validation. Only its Tauri transport imports the desktop API. `src/sandbox/` supplies controlled responses. Rust retains product state and command validation.

## Design assets

`src/styles/tokens.css` projects the Sniptale web semantic palette and toolbar conventions. Components use these roles. The bundled Golos UI font comes from Sniptale web's UI font owner. Its SHA-256 is `ec7584959184bcbd5b6cf65c5aacc2ad3ca3afc42ec3b0976f0260c33d1900a1`. Its [upstream license](src/styles/fonts/golos-ui/LICENSE.txt) is copied without modification.

The shared Fluent catalogs remain in `../resources/locales/`. The application and sandbox use the same messages. Expanded-text and RTL modes are layout stress tests. They do not establish support for another production language.

[ADR 0008](../docs/architecture/adr/0008-tauri-presentation-boundary.md) owns migration, lifecycle, and system-WebView requirements. The [delivery plan](../docs/design/delivery-plan.md) records unfinished work.
