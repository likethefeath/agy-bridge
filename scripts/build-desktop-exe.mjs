#!/usr/bin/env node
// Build the native single-file Windows desktop GUI executable (`dist/ag-bridge.exe`)
// from `desktop/` (Rust + eframe + embedded axum/reqwest bridge) and write `.sha256`.
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const desktopDir = path.join(root, "desktop");
const outDir = path.join(root, "dist");
const outExe = path.join(outDir, "ag-bridge.exe");

console.log("+ cargo build --release (di desktop/)");
const r = spawnSync("cargo", ["build", "--release"], { cwd: desktopDir, stdio: "inherit" });
if (r.status !== 0) {
  throw new Error(`cargo build --release gagal (exit ${r.status})`);
}

const builtExe = path.join(desktopDir, "target", "release", "ag-bridge.exe");
if (!fs.existsSync(builtExe)) {
  throw new Error(`Binary tidak ditemukan: ${builtExe}`);
}

fs.mkdirSync(outDir, { recursive: true });
fs.copyFileSync(builtExe, outExe);

const buf = fs.readFileSync(outExe);
const digest = crypto.createHash("sha256").update(buf).digest("hex");
fs.writeFileSync(`${outExe}.sha256`, `${digest}  ag-bridge.exe\n`);

console.log(`\nSelesai: ${outExe}`);
console.log(`Ukuran : ${buf.length} byte (${(buf.length / 1048576).toFixed(2)} MiB)`);
console.log(`SHA256 : ${digest}  (juga ditulis ke ${outExe}.sha256)`);
