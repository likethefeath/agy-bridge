# AGY Bridge

> [English](README.md) · **Bahasa Indonesia**

Bridge lokal untuk **Antigravity IDE** dan **Antigravity Desktop App**: menerima request Gemini/CloudCode di `127.0.0.1:50999`, mengonversinya ke format OpenAI `chat/completions`, dan meneruskannya ke **endpoint OpenAI-compatible mana pun dengan API key kamu sendiri**.

Tidak berafiliasi dengan Google atau penyedia layanan pihak ketiga mana pun. Gunakan dengan akun dan API key milikmu sendiri, atas risiko sendiri, sesuai ketentuan layanan yang berlaku.

> [!CAUTION]
> **Use at Your Own Risk (Risiko Ditanggung Pengguna):**
> Perangkat lunak ini disediakan sebagaimana adanya (*as-is*) tanpa jaminan apa pun, **termasuk tidak menjamin akun kamu tidak akan terkena pembatasan, suspend, atau ban**. Gunakan dengan akun dan API key milikmu sendiri, atas risiko sendiri, sesuai ketentuan layanan yang berlaku.

## Pilih Panduan

- [**Panduan 1 — Versi Rust (`ag-bridge.exe` Desktop Native Windows)**](#panduan-1-versi-rust-ag-bridgeexe--desktop-native-windows) *(direkomendasikan: 1 file portabel, tanpa install, tanpa browser)*
- [**Panduan 2 — Versi JavaScript / Web (Node.js + Browser UI)**](#panduan-2-versi-javascript--web-nodejs--browser-ui) *(lintas OS: Windows, macOS, Linux)*

---

## Panduan 1: Versi Rust (`ag-bridge.exe` — Desktop Native Windows)

Cukup **1 file** portabel (`ag-bridge.exe`). Tidak perlu install, tidak butuh Node.js/Rust/Python, tidak ada jendela terminal hitam, dan tidak membuka browser.

### Download
- **Halaman Release (v0.2.2):** https://github.com/likethefeath/agy-bridge/releases/tag/v0.2.2
- **Direct download `ag-bridge.exe`:** https://github.com/likethefeath/agy-bridge/releases/download/v0.2.2/ag-bridge.exe
- **Checksum `ag-bridge.exe.sha256`:** https://github.com/likethefeath/agy-bridge/releases/download/v0.2.2/ag-bridge.exe.sha256

### Kebutuhan
- **Windows 10 / 11 (64-bit)**
- **Antigravity IDE** atau **Antigravity Desktop App** sudah terinstall dan login akun Google
- **Base URL** + **API Key** endpoint OpenAI-compatible milikmu sendiri

### Langkah pakai

1. **Jalankan `ag-bridge.exe`**
   Taruh `ag-bridge.exe` di folder mana pun (misalnya Desktop atau `C:\Tools\AGY Bridge`), lalu dobel klik.
   - Jika muncul peringatan **Windows SmartScreen** (exe belum bertanda tangan sertifikat), klik **More info → Run anyway**.
   - Jika dibuka dua kali, jendela yang sudah berjalan otomatis difokuskan kembali (*single-instance*).

2. **Isi endpoint & tes (tab `Utama`)**
   - **Base URL**: alamat endpoint OpenAI-compatible, contoh `https://example.com/v1` (akhiran `/chat/completions` dibersihkan otomatis).
   - **API Key**: API key milikmu (prefix `Bearer ` dibersihkan otomatis). Klik **Lihat** kalau mau mengecek isian.
   - Klik **Tes Koneksi** → daftar model dimuat ke dropdown **Model Default** (bisa dicari / diketik manual).
   - Klik **Tes Chat** → memastikan model benar-benar membalas sebelum dipakai di Antigravity (timeout 120 detik).
   - Klik **Simpan** → pengaturan tersimpan ke `config.json` **di folder yang sama dengan `ag-bridge.exe`**.

3. **Atur pemetaan model (opsional, tab `Mapping`)**
   Tiap slot dropdown model Antigravity (Gemini Neon Extra High, Carbon, Helium, Hydrogen, Orchestrator, Claude Opus 5.5, Claude Sonnet 5.5) bisa diarahkan ke model endpoint berbeda. Kosongkan slot untuk mengikuti **Model Default**. Klik **Simpan Pemetaan** setelah mengubah.

4. **Hubungkan ke Antigravity**
   - **Antigravity IDE**:
     1. Klik tombol hijau **Hubungkan** di tab **Utama** (menulis `jetski.cloudCodeUrl` ke `settings.json` dan menyetel env User `CLOUD_CODE_URL`).
     2. **Tutup total** semua jendela Antigravity IDE yang sedang terbuka.
     3. Klik **Buka Antigravity IDE** dari dalam aplikasi.
   - **Antigravity Desktop App (non-IDE)**:
     1. Tutup Antigravity App terlebih dahulu.
     2. Buka tab **App & Log** → pastikan path `resources/app.asar` terdeteksi (atau klik **Browse** untuk memilih manual).
     3. Klik **Hubungkan App** (backup asli dibuat otomatis sebagai `app.asar.ag-bridge-backup`).
     4. Kembali ke tab **Utama**, klik **Buka Antigravity**.

5. **Kembali ke standar Google**
   - **IDE**: klik **Putuskan** di tab **Utama**, lalu tutup & buka ulang Antigravity IDE.
   - **Desktop App**: tutup App, buka tab **App & Log**, klik **Putuskan App** (file `app.asar` asli dipulihkan dari backup).

> **Penting:** Biarkan jendela `ag-bridge.exe` tetap berjalan selama status **Terhubung**. Kalau ditutup, chat di Antigravity akan gagal tersambung sampai bridge dibuka lagi atau kamu klik **Putuskan**.

### Penjelasan tab & indikator

| Bagian | Fungsi |
| --- | --- |
| **Pin** (pojok kanan atas) | Menjaga jendela selalu di atas aplikasi lain (*always-on-top*). |
| **Badge status** (pojok kanan atas) | `Terhubung` (hijau), `Setengah` (kuning — klik **Hubungkan** ulang), atau `Terputus` (abu). |
| **Tab `Utama`** | Form Base URL, API Key, Model Default searchable, tombol `Tes Koneksi` / `Tes Chat` / `Simpan`, tombol `Hubungkan` / `Putuskan`, serta shortcut **Buka Antigravity IDE** & **Buka Antigravity**. |
| **Tab `Mapping`** | Pemetaan model per slot dropdown Antigravity. |
| **Tab `App & Log`** | Patch/restore `resources/app.asar` untuk Desktop App, info sistem & lokasi `config.json` (tombol **Buka Folder Config**), serta log request terakhir beserta status HTTP & latensi. |
| **Indikator bawah** | `Layanan Custom · 127.0.0.1:50999` (hijau, berdenyut saat ada request chat) atau `Layanan Google (Terputus)` (biru). |

### Mode Headless (`ag-bridge.exe`)

```powershell
.\ag-bridge.exe --headless
```

### Verifikasi file (`SHA256`)

Jika release menyertakan `ag-bridge.exe.sha256`, cocokkan di PowerShell atau CMD:

```powershell
Get-FileHash ".\ag-bridge.exe" -Algorithm SHA256
```

```cmd
certutil -hashfile ag-bridge.exe SHA256
```

### Build `.exe` Rust sendiri

Butuh Rust toolchain (`cargo`) dan Node.js:

```bash
npm run build:exe          # Build native Windows GUI -> dist/ag-bridge.exe (+ .sha256)
npm run test:exe           # Tes E2E otomatis terhadap dist/ag-bridge.exe --headless
```

Binary di `desktop/` dikompilasi dengan static CRT (`+crt-static` di `desktop/.cargo/config.toml`) sehingga menjadi 1 file `.exe` mandiri tanpa DLL tambahan. Tidak ada `config.json` atau API key lokal yang ikut tertanam.

---

## Panduan 2: Versi JavaScript / Web (Node.js + Browser UI)

Cocok kalau kamu ingin menjalankan langsung dari source code, melakukan modifikasi cepat, atau memakai di **macOS / Linux / Windows** (`v0.1.2`).

### Kebutuhan
- **Node.js >= 18** (unduh dari https://nodejs.org)

### Cara pakai satu klik (tanpa terminal)

1. **Jalankan launcher** sesuai OS:
   - **Windows:** dobel klik `start.bat`
   - **macOS:** dobel klik `start.command`
   - **Linux:** jalankan `start.sh`
   Browser otomatis terbuka ke `http://127.0.0.1:50999/`.
2. **Tab `Utama` — Endpoint, API Key & Koneksi**:
   - Isi **Base URL** endpoint kamu dan **API Key** (klik **Lihat** untuk mengecek isian).
   - Klik **Tes Koneksi** untuk memuat daftar model ke combobox searchable **Model Default** (ketik untuk memfilter).
   - Klik **Tes Chat Nyata** untuk memastikan model benar-benar membalas (timeout 120 detik + detail error asli + fallback SSE/reasoning).
   - Klik **Simpan**.
   - Klik **Hubungkan ke Antigravity IDE** (menyetel `jetski.cloudCodeUrl` di `settings.json` dan env User `CLOUD_CODE_URL` di Windows), tutup total semua jendela IDE, lalu klik **Buka Antigravity IDE** (atau klik **Buka Antigravity App** untuk desktop app). Klik **Putuskan** untuk kembali ke standar Google.
3. **Tab `Mapping` — Pemetaan Model per Pilihan Antigravity (opsional)**:
   - Pilih model endpoint untuk tiap slot dropdown (Gemini Neon Extra High, Gemini Carbon Medium, Gemini Helium Medium, Gemini Hydrogen Medium, Orchestrator Gemini Neon Extra High, Claude Opus 5.5 Medium, Claude Sonnet 5.5 Medium).
   - Kosongkan (atau klik **Kosongkan Semua**) untuk mengikuti model default, lalu klik **Simpan Pemetaan**.
   - Di dropdown Antigravity, model tujuan tampil di depan diikuti nama bawaan, mis. `nama-model (Gemini Neon)`; klik ikon **Refresh (`↻`)** di dropdown Model IDE atau restart IDE agar nama barunya langsung muncul.
4. **Tab `App & Log` — Antigravity App (desktop), Info Sistem & Log Request**:
   - Tutup Antigravity App terlebih dahulu, kosongkan path `app.asar` untuk deteksi otomatis (atau isi manual), klik **Hubungkan ke Antigravity App** (backup dibuat otomatis), lalu buka lagi App-nya. Klik **Putuskan App** untuk memulihkan `app.asar` asli.
   - Pantau status sistem, lokasi `config.json`, serta log request terakhir (status HTTP, latensi, dan error).

Jendela launcher harus tetap terbuka selama bridge dipakai; tutup jendela itu untuk menghentikan bridge.

### Cara manual (terminal)

```bash
cp config.example.json config.json   # lalu edit
npm start
```

Contoh isi `config.json` (tidak ikut ter-commit, ada di `.gitignore`):

```json
{
  "host": "127.0.0.1",
  "port": 50999,
  "baseUrl": "https://example.com/v1",
  "apiKey": "API_KEY_KAMU",
  "defaultModel": "nama-model-di-endpoint-kamu",
  "modelMap": { "MODEL_PLACEHOLDER_M408": "nama-model-di-endpoint-kamu" }
}
```

Semua config juga bisa diberikan lewat environment variable:
`BRIDGE_HOST`, `BRIDGE_PORT`, `BRIDGE_BASE_URL`, `BRIDGE_API_KEY`, `BRIDGE_MODEL`, `BRIDGE_CONFIG`, `AGY_DEBUG_PAYLOAD=1`.

### Perintah CLI helper & tes (Node.js)

```bash
npm run setup        # Set jetski.cloudCodeUrl (+ CLOUD_CODE_URL di Windows) & backup settings.json
npm run unsetup      # Hapus setting & kembali ke standar Google
npm run patch-app    # Patch resources/app.asar untuk Desktop App
npm run unpatch-app  # Pulihkan backup app.asar
npm test             # Jalankan suite tes Node.js (mock lokal, tanpa API key asli)
```

Cek status server yang sedang jalan:

```bash
curl http://127.0.0.1:50999/health
```

### Build `.exe` varian Node SEA (opsional)

```bash
npm run build:exe:web      # Windows x64 Node SEA (konsol + web UI browser)
npm run build:exe:linux    # Binary Linux dari Node lokal (smoke test)
```

---

## Perhitungan Usage & Troubleshooting (Berlaku untuk Keduanya)

### Bagaimana usage dihitung?
- Semua request chat/agent (`streamGenerateContent` & `generateContent`) dikirim **100% ke endpoint kamu sendiri** — memotong kuota endpoint kamu, **bukan** kuota bawaan Antigravity.
- Baik pada versi Rust (`ag-bridge.exe` `v0.2.2`) maupun versi JavaScript / Web (`v0.1.2`), metadata akun & daftar dropdown model (`loadCodeAssist`, `fetchAvailableModels`, `fetchUserInfo`, `fetchAdminControls`, `listExperiments`) disinkronkan dari Google CloudCode agar struktur dropdown model (`models` + `groupedModels`) dan login Google tetap utuh (0 token chat), lalu nama tiap grup & model di dropdown ditulis ulang sebagai `<model-target> (<nama asli>)`.

### Troubleshooting
- **Daftar model Antigravity menampilkan `No models available`**:
  Pastikan `ag-bridge.exe` versi terbaru sedang jalan dan statusnya **Terhubung**, lalu klik **Refresh** di dropdown Model (atau tutup total & buka ulang IDE).
- **Panel Agent kanan sempat kosong saat IDE dibuka**:
  Tekan `Ctrl+Shift+P` → jalankan **`Developer: Reload Window`**, atau klik **`Antigravity`** di status bar bawah → **Focus Panel**.
- **Tombol `Tes Chat` timeout / gagal**:
  Periksa pesan error di banner merah. Pastikan nama model benar dan mendukung endpoint `/chat/completions`.
- **Update Antigravity Desktop App menimpa patch**:
  Setiap update App akan mengganti `resources/app.asar`. Tutup App lalu klik **Hubungkan App** lagi.
- **Exe gagal jalan / crash**:
  Cek file log `%APPDATA%\AGY Bridge\crash.log`.
- **Memindahkan `ag-bridge.exe` ke folder lain**:
  Pindahkan juga file `config.json` di sebelahnya kalau mau pengaturan & API key ikut terbawa. **Jangan bagikan `config.json`** saat mengirim exe ke orang lain.

---

## Yang didukung & Keamanan

- `streamGenerateContent` (SSE) dan `generateContent`, termasuk wrapper CloudCode `{request: ...}` / `{response: ...}`, path `/v1beta/models/<model>:...`, dan path multi-slash dari patch `app.asar`.
- Konversi dua arah: `contents`/`parts` (teks + `inlineData` gambar), `systemInstruction`, `generationConfig`, normalisasi JSON Schema `functionDeclarations` → OpenAI `tools`, `functionCall`/`functionResponse` dengan FIFO `tool_call_id`, perakitan fragmen streaming `tool_calls`, `reasoning_content` → `thought`, `finish_reason`, dan `usageMetadata`.
- Auto-retry saat upstream menolak parameter opsional (`max_tokens` besar / `stream_options`).
- Fallback parse untuk upstream yang membalas `application/json` saat diminta streaming.
- Debug payload: jalankan dengan `AGY_DEBUG_PAYLOAD=1` untuk menyimpan request terakhir ke `last_payload.json` (berisi isi chat; jangan dibagikan).
- Listener hanya bind ke loopback (`127.0.0.1`) dan menolak host non-loopback kecuali disetel `BRIDGE_ALLOW_NON_LOOPBACK=1`; jangan expose port ini ke jaringan publik.
- Endpoint admin HTTP `/api/*`:
  - **Versi Rust Desktop (`ag-bridge.exe`)**: dinonaktifkan secara default (GUI berkomunikasi langsung in-process); hanya aktif jika dijalankan dengan flag `--admin-api` (atau `BRIDGE_ENABLE_ADMIN_API=1`) + token header `X-Bridge-Token`.
  - **Versi JS / Web (`src/server.js`)**: dilindungi token sesi acak (`X-Bridge-Token`), validasi ketat header `Host`, `Origin`, `Sec-Fetch-Site`, `Content-Type: application/json`, anti-framing (`X-Frame-Options: DENY`), dan batas ukuran body (256 KB untuk `/api/*`, 64 MB untuk proxy/chat).
- Proteksi lintas host: API key tersimpan **tidak pernah** dikirim otomatis ke `baseUrl` dengan host/origin berbeda (baik di server maupun UI); redirect HTTP lintas host dari upstream juga diblokir.
- `GET /health` hanya mengembalikan status ringkas `{ ok, status, service, version }` tanpa membocorkan `baseUrl`, path lokal, atau log request.
- API key disimpan plaintext di `config.json` lokalmu (mode `0600` di POSIX); jaga file itu.

## Struktur

- `desktop/` — aplikasi desktop native Windows (Rust + `eframe` + `axum` + `reqwest`)
  - `desktop/src/main.rs` — entry point GUI/headless, single-instance guard, crash log
  - `desktop/src/ui.rs` — antarmuka desktop (`Utama`, `Mapping`, `App & Log`)
  - `desktop/src/server.rs` — server HTTP/SSE lokal, CloudCode proxy/merge, API internal
  - `desktop/src/convert.rs` — konversi Gemini ↔ OpenAI
  - `desktop/src/antigravity.rs` — integrasi `settings.json`, env `CLOUD_CODE_URL`, launcher IDE/App
  - `desktop/src/app_patch.rs` — patch/restore endpoint di `app.asar`
  - `desktop/src/config.rs` — load/save `config.json`, model mapping & alias
- `public/index.html` — UI web (disajikan di `/` pada versi Node.js)
- `start.bat` / `start.command` / `start.sh` — launcher satu klik (versi Node.js)
- `src/` — implementasi server, konverter, dan patcher versi Node.js
- `scripts/` — script build exe (`build-desktop-exe.mjs`, `build-exe.mjs`) & helper CLI
- `test/` — tes integrasi & E2E (`desktop-exe-test.mjs`, `mock-test.mjs`, `ui-test.mjs`, `app-patch-test.mjs`)
