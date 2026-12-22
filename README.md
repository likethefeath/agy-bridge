# AGY Bridge

> **English** · [Bahasa Indonesia](README.id.md)

Local bridge for **Antigravity IDE** and **Antigravity Desktop App**: accepts Gemini/CloudCode requests on `127.0.0.1:50999`, converts them to OpenAI `chat/completions` format, and forwards them to **any OpenAI-compatible endpoint with your own API key**.

Not affiliated with Google or any third-party service provider. Use with your own account and API key, at your own risk, in compliance with the applicable terms of service.

> [!CAUTION]
> **Use at Your Own Risk:**
> This software is provided *as-is* without any warranty of any kind, **including no guarantee that your account will not face rate limits, suspension, or a ban**. Use with your own account and API key, at your own risk, in accordance with applicable terms of service.

## Choose a Guide

- [**Guide 1 — Rust Version (`ag-bridge.exe` Native Windows Desktop)**](#guide-1-rust-version-ag-bridgeexe--native-windows-desktop) *(recommended: single portable file, no installation, no browser)*
- [**Guide 2 — JavaScript / Web Version (Node.js + Browser UI)**](#guide-2-javascript--web-version-nodejs--browser-ui) *(cross-platform: Windows, macOS, Linux)*

---

## Guide 1: Rust Version (`ag-bridge.exe` — Native Windows Desktop)

Just **1 portable file** (`ag-bridge.exe`). No installation needed, no Node.js/Rust/Python required, no black terminal window, and no browser pop-up.

### Download
- **Release Page (v0.2.2):** https://github.com/likethefeath/agy-bridge/releases/tag/v0.2.2
- **Direct Download `ag-bridge.exe`:** https://github.com/likethefeath/agy-bridge/releases/download/v0.2.2/ag-bridge.exe
- **Checksum `ag-bridge.exe.sha256`:** https://github.com/likethefeath/agy-bridge/releases/download/v0.2.2/ag-bridge.exe.sha256

### Requirements
- **Windows 10 / 11 (64-bit)**
- **Antigravity IDE** or **Antigravity Desktop App** installed and signed in with a Google account
- Your own OpenAI-compatible endpoint **Base URL** + **API Key**

### Quick Start

1. **Run `ag-bridge.exe`**
   Place `ag-bridge.exe` in any folder (e.g., Desktop or `C:\Tools\AGY Bridge`) and double-click it.
   - If **Windows SmartScreen** appears (the binary is unsigned), click **More info → Run anyway**.
   - Opening it twice automatically focuses the existing window (*single-instance*).

2. **Configure endpoint & test (`Utama` / Main tab)**
   - **Base URL**: your OpenAI-compatible endpoint URL, e.g. `https://example.com/v1` (trailing `/chat/completions` is stripped automatically).
   - **API Key**: your API key (`Bearer ` prefix is stripped automatically). Click **Lihat** to reveal it.
   - Click **Tes Koneksi** (Test Connection) → loads available models into the searchable **Model Default** dropdown (or type manually).
   - Click **Tes Chat** (Test Chat) → verifies the model actually replies before using it in Antigravity (120s timeout).
   - Click **Simpan** (Save) → saves settings to `config.json` **in the same folder as `ag-bridge.exe`**.

3. **Configure model mapping (optional, `Mapping` tab)**
   Each Antigravity model dropdown slot (Gemini Neon Extra High, Carbon, Helium, Hydrogen, Orchestrator, Claude Opus 5.5, Claude Sonnet 5.5) can be routed to a different target model. Leave a slot blank to follow **Model Default**, then click **Simpan Pemetaan**.

4. **Connect to Antigravity**
   - **Antigravity IDE**:
     1. Click the green **Hubungkan** (Connect) button in the **Utama** tab (sets `jetski.cloudCodeUrl` in `settings.json` and the Windows User env var `CLOUD_CODE_URL`).
     2. **Completely close** all open Antigravity IDE windows.
     3. Click **Buka Antigravity IDE** directly from the app.
   - **Antigravity Desktop App (non-IDE)**:
     1. Close Antigravity App first.
     2. Open the **App & Log** tab → confirm `resources/app.asar` is detected (or click **Browse** to pick it manually).
     3. Click **Hubungkan App** (an original backup is automatically created as `app.asar.ag-bridge-backup`).
     4. Return to the **Utama** tab and click **Buka Antigravity**.

5. **Restore default Google mode**
   - **IDE**: click **Putuskan** (Disconnect) in the **Utama** tab, then fully restart Antigravity IDE.
   - **Desktop App**: close the App, open **App & Log**, and click **Putuskan App** (restores the original `app.asar` from backup).

> **Important:** Keep the `ag-bridge.exe` window running while **Connected**. If closed, Antigravity chats will fail to connect until you reopen the bridge or click **Putuskan**.

### Tabs & Indicators

| Element | Purpose |
| --- | --- |
| **Pin** (top right) | Keeps the window always on top (*always-on-top*). |
| **Status badge** (top right) | `Terhubung` (green), `Setengah` (yellow — click **Hubungkan** again), or `Terputus` (gray). |
| **`Utama` tab** | Base URL, API Key, searchable Model Default, `Tes Koneksi` / `Tes Chat` / `Simpan`, `Hubungkan` / `Putuskan`, and **Buka Antigravity IDE** / **Buka Antigravity** launchers. |
| **`Mapping` tab** | Per-slot model routing for the Antigravity model picker. |
| **`App & Log` tab** | `resources/app.asar` patcher/restorer for Desktop App, system info & `config.json` path (**Buka Folder Config**), and recent request log with HTTP status & latency. |
| **Bottom indicator** | `Layanan Custom · 127.0.0.1:50999` (green, pulses on chat traffic) or `Layanan Google (Terputus)` (blue). |

### Headless Mode (`ag-bridge.exe`)

```powershell
.\ag-bridge.exe --headless
```

### File Verification (`SHA256`)

Verify the release binary against `ag-bridge.exe.sha256` using PowerShell or CMD:

```powershell
Get-FileHash ".\ag-bridge.exe" -Algorithm SHA256
```

```cmd
certutil -hashfile ag-bridge.exe SHA256
```

### Build the Rust `.exe` Yourself

Requires Rust (`cargo`) and Node.js:

```bash
npm run build:exe          # Build native Windows GUI -> dist/ag-bridge.exe (+ .sha256)
npm run test:exe           # Automated E2E tests against dist/ag-bridge.exe --headless
```

The binary in `desktop/` is compiled with static CRT (`+crt-static` in `desktop/.cargo/config.toml`) so it runs as a single standalone `.exe` with no extra DLLs. No local `config.json` or API keys are ever embedded.

---

## Guide 2: JavaScript / Web Version (Node.js + Browser UI)

Best if you want to run directly from source, customize quickly, or use on **macOS / Linux / Windows** (`v0.1.2`).

### Requirements
- **Node.js >= 18** (download from https://nodejs.org)

### One-Click Launch (No Terminal)

1. **Run the launcher** for your OS:
   - **Windows:** double-click `start.bat`
   - **macOS:** double-click `start.command`
   - **Linux:** run `start.sh`
   Your browser opens automatically to `http://127.0.0.1:50999/`.
2. **`Utama` tab — Endpoint, API Key & Connection**:
   - Enter your **Base URL** and **API Key** (click **Lihat** to inspect).
   - Click **Tes Koneksi** to load models into the searchable **Model Default** combobox.
   - Click **Tes Chat Nyata** to verify a real `/chat/completions` reply (120s timeout + unwrapped error details + SSE/reasoning fallback).
   - Click **Simpan**.
   - Click **Hubungkan ke Antigravity IDE** (sets `jetski.cloudCodeUrl` in `settings.json` and Windows User env `CLOUD_CODE_URL`), fully close all IDE windows, then click **Buka Antigravity IDE** (or **Buka Antigravity App** for the desktop app). Click **Putuskan** to revert to Google defaults.
3. **`Mapping` tab — Per-Model Routing (optional)**:
   - Map any of the 7 Antigravity dropdown slots to a specific endpoint model, or leave empty (**Kosongkan Semua**) to follow the default model, then click **Simpan Pemetaan**.
   - In Antigravity's model picker, your target model appears first followed by the built-in name, e.g. `target-model (Gemini Neon)`; click **Refresh (`↻`)** in the IDE model dropdown or restart the IDE.
4. **`App & Log` tab — Desktop App Patching, System Info & Logs**:
   - Close Antigravity App first, leave the `app.asar` path empty for auto-detection (or enter it manually), click **Hubungkan ke Antigravity App** (backup created automatically), then reopen the App. Click **Putuskan App** to restore the original `app.asar`.
   - Monitor system status, `config.json` location, and recent requests (HTTP status, latency, and errors).

Keep the launcher window open while using the bridge; close it to stop the server.

### Manual Terminal Launch

```bash
cp config.example.json config.json   # then edit
npm start
```

Example `config.json` (git-ignored, never committed):

```json
{
  "host": "127.0.0.1",
  "port": 50999,
  "baseUrl": "https://example.com/v1",
  "apiKey": "YOUR_API_KEY",
  "defaultModel": "your-endpoint-model-name",
  "modelMap": { "MODEL_PLACEHOLDER_M408": "your-endpoint-model-name" }
}
```

All config fields can also be passed via environment variables:
`BRIDGE_HOST`, `BRIDGE_PORT`, `BRIDGE_BASE_URL`, `BRIDGE_API_KEY`, `BRIDGE_MODEL`, `BRIDGE_CONFIG`, `AGY_DEBUG_PAYLOAD=1`.

### CLI Helpers & Tests (Node.js)

```bash
npm run setup        # Set jetski.cloudCodeUrl (+ CLOUD_CODE_URL on Windows) & backup settings.json
npm run unsetup      # Remove setting & revert to Google defaults
npm run patch-app    # Patch resources/app.asar for Desktop App
npm run unpatch-app  # Restore app.asar backup
npm test             # Run Node.js test suite (local mocks, no real API keys)
```

Check if the local server is running:

```bash
curl http://127.0.0.1:50999/health
```

### Build Node SEA `.exe` Variant (Optional)

```bash
npm run build:exe:web      # Windows x64 Node SEA (console + browser web UI)
npm run build:exe:linux    # Linux binary from local Node (smoke test)
```

---

## Usage Accounting & Troubleshooting (Applies to Both)

### How is usage billed?
- All chat/agent requests (`streamGenerateContent` & `generateContent`) go **100% to your own endpoint** — consuming your endpoint's quota, **not** Antigravity's built-in quota.
- In both the Rust version (`ag-bridge.exe` `v0.2.2`) and the JavaScript / Web version (`v0.1.2`), account metadata & model picker catalog (`loadCodeAssist`, `fetchAvailableModels`, `fetchUserInfo`, `fetchAdminControls`, `listExperiments`) sync from Google CloudCode so the model picker (`models` + `groupedModels`) and Google sign-in stay intact (0 chat tokens), with group & model labels rewritten as `<target-model> (<original name>)`.

### Troubleshooting
- **Antigravity model list shows `No models available`**:
  Make sure the latest `ag-bridge.exe` (or Web server) is running and **Connected**, then click **Refresh** in the Model dropdown (or fully close & reopen the IDE).
- **Right-hand Agent panel appears blank on startup**:
  Press `Ctrl+Shift+P` → run **`Developer: Reload Window`**, or click **`Antigravity`** in the bottom status bar → **Focus Panel**.
- **`Tes Chat` times out or fails**:
  Check the red error banner. Verify the model name is valid and supports `/chat/completions`.
- **Antigravity Desktop App update overwrote the patch**:
  App updates replace `resources/app.asar`. Close the App and click **Hubungkan App** again.
- **`.exe` fails to launch or crashes**:
  Check `%APPDATA%\AGY Bridge\crash.log`.
- **Moving `ag-bridge.exe` to another folder**:
  Move the adjacent `config.json` with it if you want to keep your settings & API key. **Never share `config.json`** when sending the `.exe` to someone else.

---

## Supported Features & Security

- `streamGenerateContent` (SSE) and `generateContent`, including CloudCode `{request: ...}` / `{response: ...}` wrappers, `/v1beta/models/<model>:...` paths, and slash-padded paths from the `app.asar` patch.
- Bidirectional conversion: `contents`/`parts` (text + `inlineData` images), `systemInstruction`, `generationConfig`, JSON Schema normalization (`functionDeclarations` → OpenAI `tools`), `functionCall`/`functionResponse` with FIFO `tool_call_id`, streaming `tool_calls` fragment assembly, `reasoning_content` → `thought`, `finish_reason`, and `usageMetadata`.
- Auto-retry when upstream rejects optional parameters (large `max_tokens` / `stream_options`).
- Fallback parsing when upstream returns `application/json` for a streaming request.
- Debug payload: run with `AGY_DEBUG_PAYLOAD=1` to dump the last request to `last_payload.json` (contains chat content; never share it).
- Listener binds to loopback (`127.0.0.1`) only and refuses non-loopback hosts unless `BRIDGE_ALLOW_NON_LOOPBACK=1` is explicitly set; never expose this port to public networks.
- HTTP Admin API (`/api/*`):
  - **Rust Desktop (`ag-bridge.exe`)**: disabled by default (GUI calls in-process Rust functions directly); only enabled with `--admin-api` (or `BRIDGE_ENABLE_ADMIN_API=1`) + `X-Bridge-Token` header.
  - **JS / Web (`src/server.js`)**: protected by a random per-session `X-Bridge-Token` (constant-time comparison), strict `Host`, `Origin`, `Sec-Fetch-Site`, and `Content-Type: application/json` validation, anti-framing headers (`X-Frame-Options: DENY`, `CSP: frame-ancestors 'none'`), and body size limits (`256 KB` for `/api/*`, `64 MB` for proxy/chat).
- Cross-host API key protection: stored API keys are **never** sent automatically to a `baseUrl` with a different host/origin (enforced in both server and UI with explicit host-change confirmation); cross-host HTTP redirects from upstream are also blocked.
- `GET /health` returns only minimal status `{ ok, status, service, version }` without exposing `baseUrl`, local paths, or request logs.
- API keys are stored in plaintext in your local `config.json` (`0600` on POSIX); keep that file private.

## Project Structure

- `desktop/` — native Windows desktop app (Rust + `eframe` + `axum` + `reqwest`)
  - `desktop/src/main.rs` — GUI/headless entry point, single-instance guard, crash log
  - `desktop/src/ui.rs` — desktop interface (`Utama`, `Mapping`, `App & Log`)
  - `desktop/src/server.rs` — local HTTP/SSE server, CloudCode proxy/merge, opt-in admin API
  - `desktop/src/convert.rs` — Gemini ↔ OpenAI converter
  - `desktop/src/antigravity.rs` — `settings.json`, `CLOUD_CODE_URL` env, IDE/App launchers
  - `desktop/src/app_patch.rs` — `app.asar` endpoint patcher & restorer
  - `desktop/src/config.rs` — `config.json` load/save, model mapping, cross-host & redirect guards
- `public/index.html` — Web UI (served at `/` in Node.js version)
- `start.bat` / `start.command` / `start.sh` — one-click launchers (Node.js version)
- `src/` — Node.js server, converter, and patcher implementation
- `scripts/` — `.exe` build scripts (`build-desktop-exe.mjs`, `build-exe.mjs`) & CLI helpers
- `test/` — integration, security & E2E tests (`desktop-exe-test.mjs`, `mock-test.mjs`, `ui-test.mjs`, `app-patch-test.mjs`)
