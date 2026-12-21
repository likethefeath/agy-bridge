#!/usr/bin/env node
// Patch the Antigravity desktop App endpoint to the local bridge (or restore
// with --remove). Prefer the web UI buttons; this CLI remains for scripting
// and for manual app.asar paths: node scripts/patch-antigravity-app.mjs [path]
import { setAntigravityApp } from "../src/app-patch.js";

const remove = process.argv.includes("--remove");
const manual = process.argv.slice(2).find((a) => !a.startsWith("--"));
const port = Number(process.env.BRIDGE_PORT || 50999);
const opts = manual ? { env: { ...process.env, BRIDGE_ANTIGRAVITY_APP_ASAR: manual } } : {};
const r = setAntigravityApp(port, !remove, opts);
for (const x of r.results) console.log(x.message);
if (!r.ok) {
  console.log("Instalasi Antigravity App (resources/app.asar) tidak ditemukan / tidak bisa diubah.");
  console.log("Berikan path manual: node scripts/patch-antigravity-app.mjs <path ke resources/app.asar>");
  process.exit(1);
}
console.log("Restart Antigravity App agar berlaku. Patch tertimpa setiap update App; jalankan lagi setelah update.");
