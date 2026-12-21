#!/usr/bin/env node
// Build a portable single-file executable with Node SEA (Single Executable
// Applications). No runtime dependencies are added to the bridge itself;
// esbuild + postject are fetched on demand via npx (pinned versions).
//
// Usage:
//   node scripts/build-exe.mjs                  # Windows x64 -> dist/ag-bridge.exe
//   node scripts/build-exe.mjs --platform linux # current-platform binary (smoke test)
//   node scripts/build-exe.mjs --node-version v24.22.1 --out dist/ag-bridge.exe
//
// How it works:
//   1. esbuild bundles src/server.js (ESM) into one CJS file.
//   2. `node --experimental-sea-config` turns that bundle + public/index.html
//      (embedded as the "index.html" SEA asset) into a SEA blob.
//   3. The blob is injected with postject into a copy of the official
//      Node.js binary. For Windows, node.exe is downloaded from nodejs.org
//      and verified against the official SHASUMS256.txt before use.
// The resulting exe needs no Node.js install. At runtime it reads/writes
// config.json next to the exe and opens the UI in the default browser.
// Nothing from your local config.json is embedded: only src/ + the UI.
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};
const platform = opt("platform", "win32");
const nodeVersion = opt("node-version", process.version);
if (!/^v\d+\.\d+\.\d+$/.test(nodeVersion)) throw new Error(`--node-version tidak valid: ${nodeVersion}`);
if (!["win32", "linux"].includes(platform)) {
  throw new Error(`--platform ${platform} belum didukung (win32 | linux). macOS butuh codesign removal + re-sign.`);
}
const out = path.resolve(root, opt("out", platform === "win32" ? "dist/ag-bridge.exe" : "dist/ag-bridge-linux"));
const work = path.join(root, "dist", ".sea");
fs.mkdirSync(work, { recursive: true });
fs.mkdirSync(path.dirname(out), { recursive: true });

const npx = process.platform === "win32" ? "npx.cmd" : "npx";
function run(cmd, cmdArgs) {
  console.log("+", cmd, cmdArgs.join(" "));
  const r = spawnSync(cmd, cmdArgs, { cwd: root, stdio: "inherit" });
  if (r.status !== 0) throw new Error(`${cmd} gagal (exit ${r.status})`);
}
const sha256 = (buf) => crypto.createHash("sha256").update(buf).digest("hex");

// 1. Bundle ESM -> single CJS file. import.meta.url is shimmed to __filename
//    so createRequire("node:sea") keeps working inside the SEA blob.
const bundle = path.join(work, "bundle.cjs");
run(npx, ["--yes", "esbuild@0.25.5", "src/server.js", "--bundle", "--platform=node",
  "--format=cjs", "--target=node20", `--outfile=${bundle}`,
  "--define:import.meta.url=__agImportMetaUrl",
  "--banner:js=const __agImportMetaUrl = require('node:url').pathToFileURL(__filename).href;"]);

// 2. SEA blob with the UI embedded as an asset.
const blob = path.join(work, "sea-prep.blob");
const seaConfig = path.join(work, "sea-config.json");
fs.writeFileSync(seaConfig, JSON.stringify({
  main: bundle, output: blob, disableExperimentalSEAWarning: true,
  useSnapshot: false, useCodeCache: false,
  assets: { "index.html": path.join(root, "public", "index.html") },
}, null, 2));
run(process.execPath, ["--experimental-sea-config", seaConfig]);

// 3. Obtain the target Node binary.
let nodeBinary;
if (platform === "win32") {
  const cache = path.join(work, `node-${nodeVersion}-win-x64.exe`);
  const base = `https://nodejs.org/dist/${nodeVersion}`;
  console.log(`Mengunduh SHASUMS256 resmi dari ${base}/SHASUMS256.txt`);
  const sums = await (await fetch(`${base}/SHASUMS256.txt`)).text();
  const line = sums.split("\n").find((l) => l.trim().endsWith("win-x64/node.exe"));
  if (!line) throw new Error("win-x64/node.exe tidak ada di SHASUMS256.txt");
  const expected = line.trim().split(/\s+/)[0].toLowerCase();
  if (!fs.existsSync(cache) || sha256(fs.readFileSync(cache)) !== expected) {
    console.log(`Mengunduh ${base}/win-x64/node.exe`);
    const res = await fetch(`${base}/win-x64/node.exe`);
    if (!res.ok) throw new Error(`unduh node.exe gagal: HTTP ${res.status}`);
    fs.writeFileSync(cache, Buffer.from(await res.arrayBuffer()));
  }
  const actual = sha256(fs.readFileSync(cache));
  if (actual !== expected) throw new Error(`checksum node.exe tidak cocok!\n  resmi: ${expected}\n  unduhan: ${actual}`);
  console.log(`node.exe ${nodeVersion} terverifikasi sha256=${actual}`);
  nodeBinary = cache;
} else {
  if (process.platform !== "linux") throw new Error("--platform linux harus dijalankan di Linux (memakai binary node lokal).");
  nodeBinary = process.execPath;
  console.log(`Memakai node lokal ${process.version}: ${nodeBinary}`);
}
if (nodeVersion.split(".")[0] !== process.version.split(".")[0]) {
  console.warn(`PERINGATAN: blob dibuat node ${process.version}, target ${nodeVersion} — beda major bisa gagal start.`);
}

// 4. Inject the blob into a copy of the Node binary.
fs.copyFileSync(nodeBinary, out);
if (platform !== "win32") fs.chmodSync(out, 0o755);
run(npx, ["--yes", "postject@1.0.0-alpha.6", out, "NODE_SEA_BLOB", blob,
  "--sentinel-fuse", "NODE_SEA_FUSE_fce680ab2cc467b6e072b8b5df1996b2", "--overwrite"]);

const size = fs.statSync(out).size;
const digest = sha256(fs.readFileSync(out));
fs.writeFileSync(`${out}.sha256`, `${digest}  ${path.basename(out)}\n`);
console.log(`\nSelesai: ${out}`);
console.log(`Ukuran : ${size} byte (${(size / 1048576).toFixed(1)} MiB)`);
console.log(`SHA256 : ${digest}  (juga ditulis ke ${out}.sha256)`);
console.log("Catatan: exe belum ditandatangani (unsigned) — Windows SmartScreen mungkin menampilkan peringatan 'More info' -> 'Run anyway'.");
