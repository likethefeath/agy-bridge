// Antigravity desktop App support.
//
// Unlike the IDE, the desktop App ignores jetski.cloudCodeUrl:
// its CloudCode endpoint is a hardcoded string inside resources/app.asar
// (LS_CLOUD_CODE_ENDPOINT), passed to language_server as --cloud_code_endpoint.
// Connecting the App patches that string in the user's own local installation:
//   https://daily-cloudcode-pa.googleapis.com  (41 chars)
//   http://127.0.0.1:50999///////////////////  (41 chars, slash-padded)
// Same length keeps every asar offset valid. The bridge collapses the extra
// slashes in request paths. The asar header integrity hashes (SHA256 of the
// containing file and its blocks) are recomputed in place, also same length,
// so Electron's asar integrity validation still passes.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";

export const ORIGINAL_ENDPOINT = "https://daily-cloudcode-pa.googleapis.com";
export const BACKUP_SUFFIX = ".ag-bridge-backup";
export const MAX_ASAR_BYTES = 512 * 1024 * 1024;

const WIN_RESERVED_DEVICE_RE = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i;

// Ensure user-supplied app.asar paths target a regular app.asar file (not a
// device path, symlink, arbitrary system file, or huge file that could OOM).
export function validateAppAsarPath(rawPath) {
  const trimmed = String(rawPath || "").trim();
  if (!trimmed) return { ok: false, message: "Path app.asar kosong." };
  if (/[\u0000-\u001f\u007f]/.test(trimmed)) {
    return { ok: false, message: "Path app.asar mengandung karakter tidak valid." };
  }
  if (/^\\\\[.?]\\/.test(trimmed)) {
    return { ok: false, message: "Path perangkat Windows tidak diizinkan untuk app.asar." };
  }
  const base = path.basename(trimmed);
  if (WIN_RESERVED_DEVICE_RE.test(base) || base.toLowerCase() !== "app.asar") {
    return { ok: false, message: "Path harus mengarah ke file bernama app.asar." };
  }
  const resolved = path.resolve(trimmed);
  if (fs.existsSync(resolved)) {
    let st;
    try { st = fs.lstatSync(resolved); }
    catch (e) { return { ok: false, message: `Tidak bisa memeriksa ${resolved}: ${e.message}` }; }
    if (st.isSymbolicLink() || !st.isFile()) {
      return { ok: false, message: "Path app.asar harus berupa file reguler (bukan symlink atau direktori)." };
    }
    if (st.size > MAX_ASAR_BYTES) {
      return { ok: false, message: "Ukuran file app.asar melebihi batas aman (512 MB)." };
    }
  }
  return { ok: true, path: resolved };
}

function isSafeExistingAsar(file) {
  try {
    const st = fs.lstatSync(file);
    return st.isFile() && !st.isSymbolicLink() && st.size <= MAX_ASAR_BYTES;
  } catch {
    return false;
  }
}

export function paddedEndpoint(port) {
  const base = `http://127.0.0.1:${port}`;
  if (base.length > ORIGINAL_ENDPOINT.length) throw new Error(`port tidak valid: ${port}`);
  return base + "/".repeat(ORIGINAL_ENDPOINT.length - base.length);
}

// Matches a previously applied patch for any port (same total length).
const PATCHED_RE = /http:\/\/127\.0\.0\.1:\d+\/+/g;

export function appAsarCandidates(env = process.env, home = os.homedir(), platform = process.platform) {
  let list;
  if (env.BRIDGE_ANTIGRAVITY_APP_ASAR) {
    list = env.BRIDGE_ANTIGRAVITY_APP_ASAR.split(path.delimiter).filter(Boolean);
  } else if (platform === "win32") {
    const local = env.LOCALAPPDATA || path.join(home, "AppData", "Local");
    const pf = env.ProgramFiles || "C:\\Program Files";
    list = [
      path.join(local, "Programs", "Antigravity", "resources", "app.asar"),
      path.join(local, "Programs", "antigravity", "resources", "app.asar"),
      path.join(pf, "Antigravity", "resources", "app.asar"),
    ];
  } else if (platform === "darwin") {
    list = [
      "/Applications/Antigravity.app/Contents/Resources/app.asar",
      path.join(home, "Applications/Antigravity.app/Contents/Resources/app.asar"),
    ];
  } else {
    list = [
      "/opt/Antigravity/resources/app.asar",
      "/opt/antigravity/resources/app.asar",
      path.join(home, "Apps/Antigravity/resources/app.asar"),
      path.join(home, "Apps/Antigravity-x64/resources/app.asar"),
      path.join(home, ".local/share/Antigravity/resources/app.asar"),
      path.join(home, "Antigravity/resources/app.asar"),
      path.join(home, "Antigravity-x64/resources/app.asar"),
    ];
  }
  const seen = new Set();
  return list.filter((p) => {
    const resolved = path.resolve(p);
    const key = platform === "win32" ? resolved.toLowerCase() : resolved;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

function sha256(buf) {
  return crypto.createHash("sha256").update(buf).digest("hex");
}

// Parse the asar header pickle; returns { header, headerStart, headerLen, dataStart } or null.
function parseAsarHeader(buf) {
  if (buf.length < 16) return null;
  const headerPickleSize = buf.readUInt32LE(4);
  const headerLen = buf.readUInt32LE(12);
  const headerStart = 16;
  if (headerStart + headerLen > buf.length) return null;
  let header;
  try { header = JSON.parse(buf.toString("utf8", headerStart, headerStart + headerLen)); }
  catch { return null; }
  return { header, headerStart, headerLen, dataStart: 8 + headerPickleSize };
}

function* walkFiles(node, prefix = "") {
  for (const [name, entry] of Object.entries(node.files || {})) {
    const p = prefix ? `${prefix}/${name}` : name;
    if (entry.files) yield* walkFiles(entry, p);
    else if (entry.offset !== undefined) yield { path: p, entry };
  }
}

function refreshAsarIntegrity(buf, positions) {
  const files = [];
  const parsed = parseAsarHeader(buf);
  if (!parsed) return files;
  const headerText = buf.toString("utf8", parsed.headerStart, parsed.headerStart + parsed.headerLen);
  let nextHeader = headerText;
  for (const { path: filePath, entry } of walkFiles(parsed.header)) {
    const start = parsed.dataStart + Number(entry.offset);
    const end = start + Number(entry.size);
    if (!positions.some((p) => p >= start && p < end)) continue;
    files.push(filePath);
    const integrity = entry.integrity;
    if (!integrity || integrity.algorithm !== "SHA256") continue;
    const content = buf.subarray(start, end);
    const hashes = [integrity.hash, ...(integrity.blocks || [])];
    const blockSize = integrity.blockSize || content.length;
    const fresh = [sha256(content)];
    for (let off = 0; off < content.length; off += blockSize) {
      fresh.push(sha256(content.subarray(off, Math.min(off + blockSize, content.length))));
    }
    hashes.forEach((old, i) => {
      if (old && fresh[i] && old !== fresh[i]) nextHeader = nextHeader.split(old).join(fresh[i]);
    });
  }
  if (nextHeader.length === headerText.length && nextHeader !== headerText) {
    buf.write(nextHeader, parsed.headerStart, "utf8");
  }
  return files;
}

// Replace endpoint strings in-place (same length) and refresh asar integrity
// hashes for every file that contained a replacement. Mutates a copy.
export function patchAsarBuffer(input, port) {
  const buf = Buffer.from(input);
  const replacement = Buffer.from(paddedEndpoint(port), "utf8");
  const original = Buffer.from(ORIGINAL_ENDPOINT, "utf8");
  const positions = [];
  for (let i = buf.indexOf(original); i !== -1; i = buf.indexOf(original, i + 1)) positions.push(i);
  // Re-patch from a previous port: find same-length padded endpoints.
  const text = buf.toString("latin1");
  for (const m of text.matchAll(PATCHED_RE)) {
    if (m[0].length === ORIGINAL_ENDPOINT.length && m[0] !== replacement.toString("latin1")) {
      positions.push(m.index);
    }
  }
  if (!positions.length) return { buf, count: 0, files: [] };
  for (const pos of positions) replacement.copy(buf, pos);
  const files = refreshAsarIntegrity(buf, positions);
  return { buf, count: positions.length, files };
}

export function unpatchAsarBuffer(input) {
  const buf = Buffer.from(input);
  const original = Buffer.from(ORIGINAL_ENDPOINT, "utf8");
  const text = buf.toString("latin1");
  const positions = [];
  for (const m of text.matchAll(PATCHED_RE)) {
    if (m[0].length === ORIGINAL_ENDPOINT.length) positions.push(m.index);
  }
  if (!positions.length) return { buf, count: 0, files: [] };
  for (const pos of positions) original.copy(buf, pos);
  const files = refreshAsarIntegrity(buf, positions);
  return { buf, count: positions.length, files };
}

export function appStatus(port, opts = {}) {
  const files = [];
  for (const file of appAsarCandidates(opts.env, opts.home, opts.platform)) {
    if (!fs.existsSync(file)) continue;
    let state = "unknown";
    if (!isSafeExistingAsar(file)) {
      state = "unreadable";
    } else {
      try {
        const buf = fs.readFileSync(file);
        if (buf.includes(Buffer.from(paddedEndpoint(port)))) state = "patched";
        else if (buf.includes(Buffer.from(ORIGINAL_ENDPOINT))) state = "original";
        else if ([...buf.toString("latin1").matchAll(PATCHED_RE)].some((m) => m[0].length === ORIGINAL_ENDPOINT.length)) state = "patched-other-port";
      } catch { state = "unreadable"; }
    }
    files.push({ file, state, backup: fs.existsSync(file + BACKUP_SUFFIX) });
  }
  return { found: files.length > 0, connected: files.some((f) => f.state === "patched"), files };
}

function writeAtomic(file, buf) {
  const tmp = `${file}.ag-bridge-tmp`;
  try {
    fs.writeFileSync(tmp, buf);
    fs.renameSync(tmp, file);
  } catch (e) {
    try { fs.unlinkSync(tmp); } catch {}
    throw e;
  }
}

// connect=true patches app.asar; false restores the backup (or reverse-patches).
export function setAntigravityApp(port, connect, opts = {}) {
  const results = [];
  for (const file of appAsarCandidates(opts.env, opts.home, opts.platform)) {
    if (!fs.existsSync(file)) continue;
    const check = validateAppAsarPath(file);
    if (!check.ok) {
      results.push({ file, ok: false, message: check.message });
      continue;
    }
    try {
      const current = fs.readFileSync(file);
      if (connect) {
        const { buf, count } = patchAsarBuffer(current, port);
        if (!count) {
          const already = current.includes(Buffer.from(paddedEndpoint(port)));
          results.push({ file, ok: already, message: already
            ? `Antigravity App sudah terhubung: ${file}`
            : `Endpoint tidak ditemukan di ${file} (versi App berubah?). Patch tidak dilakukan.` });
          continue;
        }
        // Backup only an unpatched original; refresh it when the App updated
        // (current is original again but a stale backup exists).
        if (current.includes(Buffer.from(ORIGINAL_ENDPOINT))) {
          fs.copyFileSync(file, file + BACKUP_SUFFIX);
        }
        writeAtomic(file, buf);
        results.push({ file, ok: true, message: `Antigravity App terhubung (patch endpoint, backup dibuat): ${file}` });
      } else {
        const backup = file + BACKUP_SUFFIX;
        if (fs.existsSync(backup)) {
          fs.copyFileSync(backup, file);
          results.push({ file, ok: true, message: `Antigravity App diputuskan (backup asli dipulihkan): ${file}` });
        } else {
          const { buf, count } = unpatchAsarBuffer(current);
          if (!count) {
            results.push({ file, ok: true, message: `Antigravity App sudah standar: ${file}` });
            continue;
          }
          writeAtomic(file, buf);
          results.push({ file, ok: true, message: `Antigravity App diputuskan (patch dibalik): ${file}` });
        }
      }
    } catch (e) {
      results.push({ file, ok: false, message: `Gagal mengubah ${file}: ${e.message}. Tutup Antigravity App dulu, dan jalankan bridge sebagai administrator bila folder instalasi dilindungi.` });
    }
  }
  return { ok: results.some((r) => r.ok), found: results.length > 0, results };
}
