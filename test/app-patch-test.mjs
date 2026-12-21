// App patch test: dummy asar with integrity, patch/unpatch + backup restore.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";
import { ORIGINAL_ENDPOINT, paddedEndpoint, patchAsarBuffer, setAntigravityApp, appStatus, appAsarCandidates } from "../src/app-patch.js";

let fail = 0;
const check = (name, cond) => { console.log(cond ? "PASS" : "FAIL", name); if (!cond) fail++; };
const sha256 = (b) => crypto.createHash("sha256").update(b).digest("hex");

function makeAsar(fileContent) {
  const blockSize = 64;
  const blocks = [];
  for (let off = 0; off < fileContent.length; off += blockSize) {
    blocks.push(sha256(fileContent.subarray(off, Math.min(off + blockSize, fileContent.length))));
  }
  const header = { files: { "main.js": { size: fileContent.length, offset: "0",
    integrity: { algorithm: "SHA256", hash: sha256(fileContent), blockSize, blocks } } } };
  const headerJson = Buffer.from(JSON.stringify(header), "utf8");
  const pad = (4 - (headerJson.length % 4)) % 4;
  const headerPickleSize = 8 + headerJson.length + pad;
  const prefix = Buffer.alloc(16);
  prefix.writeUInt32LE(4, 0);
  prefix.writeUInt32LE(headerPickleSize, 4);
  prefix.writeUInt32LE(headerPickleSize - 4, 8);
  prefix.writeUInt32LE(headerJson.length, 12);
  return Buffer.concat([prefix, headerJson, Buffer.alloc(pad), fileContent]);
}
function readHeader(buf) {
  return JSON.parse(buf.toString("utf8", 16, 16 + buf.readUInt32LE(12)));
}

const content = Buffer.from(`const LS_CLOUD_CODE_ENDPOINT = '${ORIGINAL_ENDPOINT}';\n// ${"x".repeat(200)}\n`);
const asar = makeAsar(content);
check("padded endpoint same length", paddedEndpoint(50999).length === ORIGINAL_ENDPOINT.length);

const { buf: patched, count, files } = patchAsarBuffer(asar, 50999);
check("patch replaces endpoint", count === 1 && patched.includes(Buffer.from(paddedEndpoint(50999))) && !patched.includes(Buffer.from(ORIGINAL_ENDPOINT)));
check("patch keeps size + offsets", patched.length === asar.length && files.includes("main.js"));
const dataStart = 8 + patched.readUInt32LE(4);
const newContent = patched.subarray(dataStart, dataStart + content.length);
const newHeader = readHeader(patched);
check("integrity hash refreshed", newHeader.files["main.js"].integrity.hash === sha256(newContent));
check("block hashes refreshed", newHeader.files["main.js"].integrity.blocks[0] === sha256(newContent.subarray(0, 64)));

const repatch = patchAsarBuffer(patched, 51111);
check("re-patch to other port", repatch.count === 1 && repatch.buf.includes(Buffer.from(paddedEndpoint(51111))));

// File-level: backup + restore through setAntigravityApp with manual path.
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ag-bridge-app-"));
const asarPath = path.join(tmp, "resources", "app.asar");
fs.mkdirSync(path.dirname(asarPath), { recursive: true });
fs.writeFileSync(asarPath, asar);
const opts = { env: { BRIDGE_ANTIGRAVITY_APP_ASAR: asarPath } };
const r1 = setAntigravityApp(50999, true, opts);
check("app connect patches file", r1.ok && fs.readFileSync(asarPath).includes(Buffer.from(paddedEndpoint(50999))));
check("backup is original", fs.readFileSync(asarPath + ".ag-bridge-backup").equals(asar));
check("status connected", appStatus(50999, opts).connected);
const r2 = setAntigravityApp(50999, false, opts);
check("app disconnect restores backup", r2.ok && fs.readFileSync(asarPath).equals(asar));
check("status disconnected", !appStatus(50999, opts).connected);
fs.rmSync(tmp, { recursive: true, force: true });

const winCandidates = appAsarCandidates({ LOCALAPPDATA: "C:\\Users\\Test\\AppData\\Local", ProgramFiles: "C:\\Program Files" }, "C:\\Users\\Test", "win32");
check("win32 candidates deduplicated case-insensitively", winCandidates.length === 2);

console.log(fail ? `${fail} FAILURES` : "ALL APP PATCH TESTS PASSED");
process.exit(fail ? 1 : 0);
