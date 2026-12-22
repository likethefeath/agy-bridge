// Shared Antigravity IDE settings & env logic:
// 1. Point jetski.cloudCodeUrl in settings.json at the bridge (VS Code host).
// 2. On Windows, also set/remove User env var CLOUD_CODE_URL so the spawned
//    agy.exe (--hub) backend actually routes model/chat traffic to the bridge.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";

export const ENV_VAR_NAME = "CLOUD_CODE_URL";
export const SETTINGS_BACKUP_SUFFIX = ".ag-bridge-backup";

// Strip UTF-8 BOM, // line comments, /* block comments */, and trailing commas
// outside JSON strings so VS Code JSONC settings.json files parse cleanly.
export function parseJsonc(raw) {
  const s = String(raw ?? "").replace(/^\uFEFF/, "");
  if (!s.trim()) return {};
  let out = "";
  let inStr = false;
  let esc = false;
  let inLine = false;
  let inBlock = false;
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    const next = s[i + 1];
    if (inLine) {
      if (ch === "\n" || ch === "\r") { inLine = false; out += ch; }
      continue;
    }
    if (inBlock) {
      if (ch === "*" && next === "/") { inBlock = false; i++; }
      continue;
    }
    if (inStr) {
      out += ch;
      if (esc) esc = false;
      else if (ch === "\\") esc = true;
      else if (ch === '"') inStr = false;
      continue;
    }
    if (ch === '"') { inStr = true; out += ch; continue; }
    if (ch === "/" && next === "/") { inLine = true; i++; continue; }
    if (ch === "/" && next === "*") { inBlock = true; i++; continue; }
    out += ch;
  }
  // Remove trailing commas before } or ] (outside strings).
  let cleaned = "";
  inStr = false;
  esc = false;
  for (let i = 0; i < out.length; i++) {
    const ch = out[i];
    if (inStr) {
      cleaned += ch;
      if (esc) esc = false;
      else if (ch === "\\") esc = true;
      else if (ch === '"') inStr = false;
      continue;
    }
    if (ch === '"') { inStr = true; cleaned += ch; continue; }
    if (ch === ",") {
      let j = i + 1;
      while (j < out.length && /\s/.test(out[j])) j++;
      if (out[j] === "}" || out[j] === "]") continue;
    }
    cleaned += ch;
  }
  return JSON.parse(cleaned);
}

export function candidateDirs(env = process.env, home = os.homedir(), platform = process.platform) {
  let list;
  if (env.BRIDGE_ANTIGRAVITY_DIRS) {
    list = env.BRIDGE_ANTIGRAVITY_DIRS.split(path.delimiter).filter(Boolean);
  } else if (platform === "win32") {
    const appdata = env.APPDATA || path.join(home, "AppData", "Roaming");
    list = [path.join(appdata, "Antigravity IDE", "User"), path.join(appdata, "Antigravity", "User")];
  } else if (platform === "darwin") {
    list = [
      path.join(home, "Library/Application Support/Antigravity IDE/User"),
      path.join(home, "Library/Application Support/Antigravity/User"),
    ];
  } else {
    list = [path.join(home, ".config/Antigravity IDE/User"), path.join(home, ".config/Antigravity/User")];
  }
  const seen = new Set();
  return list.filter((d) => {
    const resolved = path.resolve(d);
    const key = platform === "win32" ? resolved.toLowerCase() : resolved;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

function shouldManageUserEnv(opts = {}) {
  const env = opts.env || process.env;
  const platform = opts.platform || process.platform;
  if (opts.envStore) return true;
  if (opts.skipEnvSync || env.BRIDGE_SKIP_ENV_SYNC === "1") return false;
  if (env.BRIDGE_ANTIGRAVITY_DIRS && env.BRIDGE_SYNC_ENV !== "1") return false;
  return platform === "win32";
}

function readWinUserEnv(name) {
  const r = spawnSync("reg.exe", ["query", "HKCU\\Environment", "/v", name], {
    encoding: "utf8",
    windowsHide: true,
    timeout: 3000,
  });
  if (r.status !== 0 || !r.stdout) return null;
  const re = new RegExp(`^\\s*${name}\\s+REG_\\w+\\s+(.*)$`, "im");
  const m = r.stdout.match(re);
  return m ? m[1].trim() : null;
}

function writeWinUserEnv(name, value) {
  // .NET SetEnvironmentVariable writes HKCU\Environment and broadcasts
  // WM_SETTINGCHANGE so newly opened IDE/terminals see the change immediately.
  const psValue = value ? `'${String(value).replace(/'/g, "''")}'` : "$null";
  const ps = spawnSync(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-Command", `[System.Environment]::SetEnvironmentVariable('${name}', ${psValue}, 'User')`],
    { encoding: "utf8", windowsHide: true, timeout: 10000 },
  );
  if (ps.status === 0) return { ok: true };
  if (value) {
    const sx = spawnSync("setx.exe", [name, value], { encoding: "utf8", windowsHide: true, timeout: 10000 });
    if (sx.status === 0) return { ok: true };
    return { ok: false, message: (ps.stderr || sx.stderr || "gagal menyetel env CLOUD_CODE_URL").trim() };
  }
  const rd = spawnSync("reg.exe", ["delete", "HKCU\\Environment", "/v", name, "/f"], {
    encoding: "utf8",
    windowsHide: true,
    timeout: 5000,
  });
  // reg delete returns non-zero when value already absent; verify it's gone.
  if (rd.status === 0 || readWinUserEnv(name) === null) return { ok: true };
  return { ok: false, message: (ps.stderr || rd.stderr || "gagal menghapus env CLOUD_CODE_URL").trim() };
}

function getEnvValue(opts = {}) {
  if (opts.envStore) return opts.envStore.get(ENV_VAR_NAME) ?? null;
  if (!shouldManageUserEnv(opts)) return (opts.env || process.env)[ENV_VAR_NAME] ?? null;
  return readWinUserEnv(ENV_VAR_NAME);
}

function setEnvValue(value, opts = {}) {
  if (opts.envStore) {
    opts.envStore.set(ENV_VAR_NAME, value);
    return { ok: true };
  }
  if (!shouldManageUserEnv(opts)) return { ok: true, skipped: true };
  return writeWinUserEnv(ENV_VAR_NAME, value);
}

export function antigravityStatus(port, opts = {}) {
  const url = `http://127.0.0.1:${port}`;
  const files = [];
  for (const dir of candidateDirs(opts.env, opts.home, opts.platform)) {
    const file = path.join(dir, "settings.json");
    if (!fs.existsSync(file)) continue;
    let value = null, parseError = false;
    try { value = parseJsonc(fs.readFileSync(file, "utf8"))["jetski.cloudCodeUrl"] ?? null; }
    catch { parseError = true; }
    files.push({ file, cloudCodeUrl: value, parseError });
  }
  const settingsConnected = files.some((f) => f.cloudCodeUrl === url);
  const envManaged = shouldManageUserEnv(opts);
  const envUrl = getEnvValue(opts);
  const envConnected = envUrl === url;
  const connected = envManaged ? (settingsConnected && envConnected) : settingsConnected;
  return {
    found: files.length > 0,
    connected,
    settingsConnected,
    envManaged,
    envConnected,
    envUrl,
    url,
    files,
  };
}

// connect=true sets jetski.cloudCodeUrl + User env CLOUD_CODE_URL; false removes both.
export function setAntigravity(port, connect, opts = {}) {
  const url = `http://127.0.0.1:${port}`;
  const results = [];
  for (const dir of candidateDirs(opts.env, opts.home, opts.platform)) {
    const file = path.join(dir, "settings.json");
    if (!fs.existsSync(file)) continue;
    let settings;
    try { settings = parseJsonc(fs.readFileSync(file, "utf8")); }
    catch {
      results.push({ file, ok: false, message: `settings.json gagal dibaca. Edit manual: "jetski.cloudCodeUrl": "${url}"` });
      continue;
    }
    const backup = file + SETTINGS_BACKUP_SUFFIX;
    if (!fs.existsSync(backup)) {
      try { fs.copyFileSync(file, backup); } catch {}
    }
    if (connect) settings["jetski.cloudCodeUrl"] = url;
    else delete settings["jetski.cloudCodeUrl"];
    const tmp = `${file}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(settings, null, 2) + "\n");
    fs.renameSync(tmp, file);
    results.push({ file, ok: true, message: connect ? `Terhubung (settings.json): ${file}` : `Diputuskan (settings.json): ${file}` });
  }

  const fileResults = results.filter((r) => !String(r.file).startsWith("ENV:"));
  let envOk = true;
  if (shouldManageUserEnv(opts) && (fileResults.some((r) => r.ok) || (!connect && getEnvValue(opts)))) {
    const envRes = setEnvValue(connect ? url : null, opts);
    envOk = envRes.ok;
    results.push({
      file: `ENV:${ENV_VAR_NAME}`,
      ok: envRes.ok,
      message: envRes.ok
        ? (connect
          ? `Env User ${ENV_VAR_NAME} disetel ke ${url} (wajib tutup total & buka ulang Antigravity IDE)`
          : `Env User ${ENV_VAR_NAME} dihapus (wajib tutup total & buka ulang Antigravity IDE)`)
        : `Gagal mengubah env User ${ENV_VAR_NAME}: ${envRes.message}`,
    });
  }

  return {
    ok: (fileResults.some((r) => r.ok) || (!connect && results.some((r) => r.ok))) && envOk,
    found: fileResults.length > 0 || (!connect && results.length > 0),
    url,
    results,
  };
}

export function ideExeCandidates(env = process.env, home = os.homedir(), platform = process.platform) {
  if (env.BRIDGE_ANTIGRAVITY_IDE_EXE) {
    return env.BRIDGE_ANTIGRAVITY_IDE_EXE.split(path.delimiter).filter(Boolean);
  }
  if (platform === "win32") {
    const local = env.LOCALAPPDATA || path.join(home, "AppData", "Local");
    const pf = env.ProgramFiles || "C:\\Program Files";
    return [
      path.join(local, "Programs", "Antigravity IDE", "Antigravity IDE.exe"),
      path.join(local, "Programs", "Antigravity IDE", "Antigravity.exe"),
      path.join(pf, "Antigravity IDE", "Antigravity IDE.exe"),
      path.join(local, "Programs", "antigravity", "Antigravity.exe"),
      path.join(local, "Programs", "Antigravity", "Antigravity.exe"),
    ];
  }
  if (platform === "darwin") {
    return [
      "/Applications/Antigravity IDE.app/Contents/MacOS/Electron",
      "/Applications/Antigravity.app/Contents/MacOS/Electron",
    ];
  }
  return ["/usr/bin/antigravity-ide", "/usr/bin/antigravity"];
}

export function appExeCandidates(env = process.env, home = os.homedir(), platform = process.platform) {
  if (env.BRIDGE_ANTIGRAVITY_APP_EXE) {
    return env.BRIDGE_ANTIGRAVITY_APP_EXE.split(path.delimiter).filter(Boolean);
  }
  if (platform === "win32") {
    const local = env.LOCALAPPDATA || path.join(home, "AppData", "Local");
    const pf = env.ProgramFiles || "C:\\Program Files";
    return [
      path.join(local, "Programs", "Antigravity", "Antigravity.exe"),
      path.join(local, "Programs", "antigravity", "Antigravity.exe"),
      path.join(pf, "Antigravity", "Antigravity.exe"),
    ];
  }
  if (platform === "darwin") {
    return ["/Applications/Antigravity.app/Contents/MacOS/Electron"];
  }
  return ["/usr/bin/antigravity", "/opt/Antigravity/antigravity"];
}

export function openAntigravityIde(port, opts = {}) {
  const url = `http://127.0.0.1:${port}`;
  const exe = ideExeCandidates(opts.env, opts.home, opts.platform).find((p) => fs.existsSync(p));
  if (!exe) {
    return { ok: false, message: "Antigravity IDE.exe tidak ditemukan di lokasi standar." };
  }
  if (opts.dryRun) return { ok: true, exe, url };
  const connected = antigravityStatus(port, opts).connected;
  const childEnv = { ...process.env, ...(opts.env || {}) };
  if (connected) childEnv[ENV_VAR_NAME] = url;
  else delete childEnv[ENV_VAR_NAME];
  try {
    const child = spawn(exe, [], {
      detached: true,
      stdio: "ignore",
      windowsHide: false,
      env: childEnv,
    });
    child.on("error", () => {});
    child.unref();
    const message = connected
      ? `Antigravity IDE dibuka (${ENV_VAR_NAME}=${url}). Kalau jendela lama masih buka, tutup dulu semua lalu buka ulang.`
      : "Antigravity IDE dibuka (mode standar Google — belum terhubung ke bridge).";
    return { ok: true, exe, url, connected, message };
  } catch (e) {
    return { ok: false, message: `Gagal membuka ${exe}: ${e.message}` };
  }
}

export function openAntigravityApp(port, opts = {}) {
  const url = `http://127.0.0.1:${port}`;
  const exe = appExeCandidates(opts.env, opts.home, opts.platform).find((p) => fs.existsSync(p));
  if (!exe) {
    return { ok: false, message: "Antigravity App tidak ditemukan di lokasi standar." };
  }
  if (opts.dryRun) return { ok: true, exe, url };
  try {
    const child = spawn(exe, [], {
      detached: true,
      stdio: "ignore",
      windowsHide: false,
      env: { ...process.env, ...(opts.env || {}) },
    });
    child.on("error", () => {});
    child.unref();
    return { ok: true, exe, url, message: "Antigravity App dibuka." };
  } catch (e) {
    return { ok: false, message: `Gagal membuka ${exe}: ${e.message}` };
  }
}
