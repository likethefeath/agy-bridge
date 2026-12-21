#!/usr/bin/env node
// Point Antigravity at the local bridge (or remove with --remove).
// Prefer the web UI buttons; this CLI remains for scripting.
import { setAntigravity } from "../src/antigravity.js";

const remove = process.argv.includes("--remove");
const port = Number(process.env.BRIDGE_PORT || 50999);
const r = setAntigravity(port, !remove);
for (const x of r.results) console.log(x.message);
if (!r.ok) {
  console.log("settings.json Antigravity tidak ditemukan / tidak bisa diubah. Cara manual:");
  console.log(`  Buka Settings (JSON) di Antigravity, tambahkan: "jetski.cloudCodeUrl": "${r.url}"`);
  console.log(`  Dan set env User: CLOUD_CODE_URL=${r.url}`);
  process.exit(1);
}
console.log("Tutup total & buka ulang Antigravity IDE agar berlaku. Bridge harus tetap berjalan selama dipakai.");
