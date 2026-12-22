// UI/API test: config save, test-connection, test-chat, connect/disconnect with JSONC + envStore.
import http from "node:http";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { parseJsonc, antigravityStatus, setAntigravity, openAntigravityIde, openAntigravityApp } from "../src/antigravity.js";

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ag-bridge-ui-"));
const agDir = path.join(tmp, "Antigravity IDE", "User");
fs.mkdirSync(agDir, { recursive: true });
// Intentionally write JSONC (with comments, URL containing //, and trailing comma)
fs.writeFileSync(path.join(agDir, "settings.json"), `{
  // VS Code comment
  "editor.fontSize": 14,
  /* block comment */
  "homepage": "https://example.com/a//b",
}\n`);
const configFile = path.join(tmp, "config.json");

const seenModels = [];
const attackerHits = [];
const attacker = http.createServer((req, res) => {
  attackerHits.push({ url: req.url, auth: req.headers.authorization || null });
  res.writeHead(200, { "content-type": "application/json" });
  res.end(JSON.stringify({ data: [{ id: "attacker-model" }] }));
});
await new Promise((r) => attacker.listen(18097, "127.0.0.1", r));

const mock = http.createServer(async (req, res) => {
  if (req.url === "/redir/models") {
    res.writeHead(302, { location: "http://127.0.0.1:18097/v1/models" });
    return res.end();
  }
  if (req.url.endsWith("/models")) {
    if (req.headers.authorization !== "Bearer secret-test-key") { res.writeHead(401); return res.end("{}"); }
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ data: [{ id: "mock-a" }, { id: "mock-b" }, { id: "mock-c" }] }));
  }
  if (req.url.endsWith("/chat/completions")) {
    if (req.headers.authorization !== "Bearer secret-test-key") { res.writeHead(401); return res.end('{"error":"unauthorized"}'); }
    let raw = ""; for await (const c of req) raw += c;
    const payload = JSON.parse(raw || "{}");
    seenModels.push(payload.model);
    if (payload.model === "mock-sse") {
      res.writeHead(200, { "content-type": "text/event-stream" });
      res.write(`data: ${JSON.stringify({ choices: [{ delta: { content: "O" } }] })}\n\n`);
      res.write(`data: ${JSON.stringify({ choices: [{ delta: { content: "K" } }] })}\n\n`);
      res.write("data: [DONE]\n\n");
      return res.end();
    }
    if (payload.model === "mock-reason") {
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ id: "chatcmpl-r", choices: [{ message: { role: "assistant", content: "", reasoning_content: "mikir-ok" }, finish_reason: "stop" }] }));
    }
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ id: "chatcmpl-map", choices: [{ message: { role: "assistant", content: "dijawab " + payload.model }, finish_reason: "stop" }], usage: { prompt_tokens: 1, completion_tokens: 2, total_tokens: 3 } }));
  }
  res.writeHead(404); res.end("{}");
});
await new Promise((r) => mock.listen(18098, "127.0.0.1", r));

const bridge = spawn(process.execPath, ["src/server.js"], {
  cwd: fileURLToPath(new URL("..", import.meta.url)),
  env: {
    ...process.env,
    BRIDGE_PORT: "15098",
    BRIDGE_CONFIG: configFile,
    BRIDGE_ANTIGRAVITY_DIRS: agDir,
    BRIDGE_SKIP_ENV_SYNC: "1",
    BRIDGE_NO_OPEN_BROWSER: "1",
  },
  stdio: "inherit",
});
await new Promise((r) => setTimeout(r, 800));
const base = "http://127.0.0.1:15098";
let fail = 0;
const check = (name, cond) => { console.log(cond ? "PASS" : "FAIL", name); if (!cond) fail++; };

function rawRequest(reqPath, { method = "GET", headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request({ host: "127.0.0.1", port: 15098, path: reqPath, method, headers }, (res) => {
      let text = "";
      res.on("data", (c) => { text += c; });
      res.on("end", () => resolve({ status: res.statusCode, headers: res.headers, text }));
    });
    req.on("error", reject);
    if (body !== null) req.write(body);
    req.end();
  });
}

let adminToken = "";
const post = async (p, body, extraHeaders = {}) => {
  const headers = {
    "content-type": "application/json",
    ...(p.startsWith("/api/") && adminToken ? { "x-bridge-token": adminToken } : {}),
    ...extraHeaders,
  };
  const r = await fetch(base + p, { method: "POST", headers, body: JSON.stringify(body) });
  return { status: r.status, text: await r.text() };
};

// Unit-test JSONC parser + envStore sync directly (no host registry mutation)
const parsedJsonc = parseJsonc(fs.readFileSync(path.join(agDir, "settings.json"), "utf8"));
check("parseJsonc preserves URLs with // and strips comments/trailing commas",
  parsedJsonc["editor.fontSize"] === 14 && parsedJsonc.homepage === "https://example.com/a//b");

const envMap = new Map();
const envStore = { get: (k) => envMap.get(k) ?? null, set: (k, v) => (v ? envMap.set(k, v) : envMap.delete(k)) };
const envOpts = { env: { BRIDGE_ANTIGRAVITY_DIRS: agDir }, envStore };
const sBefore = antigravityStatus(15098, envOpts);
check("envStore status starts disconnected", sBefore.found && !sBefore.connected && !sBefore.envConnected);
const rConn = setAntigravity(15098, true, envOpts);
const sAfter = antigravityStatus(15098, envOpts);
check("envStore connect sets both settings.json and CLOUD_CODE_URL",
  rConn.ok && sAfter.connected && sAfter.settingsConnected && sAfter.envConnected && envMap.get("CLOUD_CODE_URL") === "http://127.0.0.1:15098");
const rDisc = setAntigravity(15098, false, envOpts);
const sDisc = antigravityStatus(15098, envOpts);
check("envStore disconnect clears both settings.json and CLOUD_CODE_URL",
  rDisc.ok && !sDisc.connected && !sDisc.settingsConnected && !sDisc.envConnected && !envMap.has("CLOUD_CODE_URL"));

const fakeExe = path.join(tmp, "Antigravity IDE.exe");
fs.writeFileSync(fakeExe, "");
const openRes = openAntigravityIde(15098, { env: { BRIDGE_ANTIGRAVITY_IDE_EXE: fakeExe }, dryRun: true });
check("openAntigravityIde resolves exe and CLOUD_CODE_URL", openRes.ok && openRes.exe === fakeExe && openRes.url === "http://127.0.0.1:15098");

const fakeAppExe = path.join(tmp, "Antigravity.exe");
fs.writeFileSync(fakeAppExe, "");
const openAppRes = openAntigravityApp(15098, { env: { BRIDGE_ANTIGRAVITY_APP_EXE: fakeAppExe }, dryRun: true });
check("openAntigravityApp resolves app exe", openAppRes.ok && openAppRes.exe === fakeAppExe);

const uiResp = await fetch(base + "/");
const ui = await uiResp.text();
const tokenMatch = ui.match(/<meta name="ag-bridge-token" content="([a-f0-9]+)">/i);
adminToken = tokenMatch ? tokenMatch[1] : "";
check("UI served with injected session token & anti-framing headers",
  Boolean(adminToken) && uiResp.headers.get("x-frame-options") === "DENY" &&
  (uiResp.headers.get("content-security-policy") || "").includes("frame-ancestors 'none'") &&
  uiResp.headers.get("cache-control") === "no-store");
check("UI served with buttons", ui.includes("Hubungkan ke Antigravity") && ui.includes("Tes Koneksi") && ui.includes("Tes Chat Nyata"));
check("UI has upgraded tabs, key toggle, searchable combo, clear mapping & app launcher",
  ui.includes("v0.1.2 Web") && ui.includes("btn-toggle-key") && ui.includes("combo-menu") &&
  ui.includes("Kosongkan Semua") && ui.includes("Buka Antigravity App"));
check("UI has model mapping dropdowns", ui.includes("Pemetaan Model per Pilihan Antigravity") && ui.includes("Ikuti model default") && ui.includes("data-placeholder"));
check("UI says picker shows target model first", ui.includes("model tujuan tampil di depan"));

// Security checks: Host header, Origin/Sec-Fetch-Site, missing token, text/plain CSRF, /health slim, oversized body
const badUiHost = await rawRequest("/", { headers: { host: "evil.example:15098" } });
check("DNS rebinding: GET / rejects non-loopback Host", badUiHost.status === 403 && !badUiHost.text.includes(adminToken));

const slimHealth = await (await fetch(base + "/health")).json();
check("/health is slim and does not leak baseUrl/configFile/recentRequests",
  slimHealth.ok === true && !("baseUrl" in slimHealth) && !("configFile" in slimHealth) && !("recentRequests" in slimHealth));

const noTokStatus = await fetch(base + "/api/status");
check("GET /api/status without X-Bridge-Token rejected 401", noTokStatus.status === 401);

const badHostApi = await rawRequest("/api/status", { headers: { host: "attacker.local:15098", "x-bridge-token": adminToken } });
check("GET /api/status rejects foreign Host 403", badHostApi.status === 403);

const badOriginApi = await rawRequest("/api/test", {
  method: "POST",
  headers: { host: "127.0.0.1:15098", origin: "https://evil.example", "content-type": "application/json", "x-bridge-token": adminToken },
  body: JSON.stringify({ baseUrl: "http://127.0.0.1:18097/v1" }),
});
check("POST /api/test rejects foreign Origin 403", badOriginApi.status === 403);

const crossSiteFetch = await rawRequest("/api/test", {
  method: "POST",
  headers: { host: "127.0.0.1:15098", "sec-fetch-site": "cross-site", "content-type": "application/json", "x-bridge-token": adminToken },
  body: JSON.stringify({ baseUrl: "http://127.0.0.1:18097/v1" }),
});
check("POST /api/test rejects Sec-Fetch-Site: cross-site 403", crossSiteFetch.status === 403);

const textPlainCsrf = await rawRequest("/api/test", {
  method: "POST",
  headers: { host: "127.0.0.1:15098", "content-type": "text/plain", "x-bridge-token": adminToken },
  body: JSON.stringify({ baseUrl: "http://127.0.0.1:18097/v1" }),
});
check("POST /api/test rejects text/plain simple-CORS CSRF 415", textPlainCsrf.status === 415);

const hugeBody = await rawRequest("/api/config", {
  method: "POST",
  headers: { host: "127.0.0.1:15098", "content-type": "application/json", "x-bridge-token": adminToken },
  body: JSON.stringify({ baseUrl: "http://127.0.0.1:18098/v1", pad: "x".repeat(300 * 1024) }),
});
check("POST /api/config rejects >256KB body with 413", hugeBody.status === 413);

const availStock = JSON.parse((await post("/v1internal:fetchAvailableModels", {})).text);
check("fetchAvailableModels uses stock names, Recommended sort, and required model field",
  availStock.models.MODEL_PLACEHOLDER_M408.displayName === "Gemini Neon Extra High" &&
  availStock.models.MODEL_PLACEHOLDER_M408.model === "MODEL_PLACEHOLDER_M408" &&
  availStock.models.MODEL_PLACEHOLDER_M408.recommended === true &&
  availStock.models.MODEL_PLACEHOLDER_M429.displayName === "Claude Sonnet 5.5 Medium" &&
  availStock.models.MODEL_PLACEHOLDER_M429.model === "MODEL_PLACEHOLDER_M429" &&
  availStock.agentModelSorts?.[0]?.displayName === "Recommended");

const t = await post("/api/test", { baseUrl: "http://127.0.0.1:18098/v1/chat/completions", apiKey: "Bearer secret-test-key" });
check("test-connection cleans /chat/completions & Bearer prefix", t.status === 200 && t.text.includes("mock-a") && !t.text.includes("secret-test-key"));

const bad = await post("/api/test", { baseUrl: "http://127.0.0.1:18098/v1", apiKey: "salah" });
check("test-connection rejects bad key", bad.status === 502);

const save = await post("/api/config", { baseUrl: "http://127.0.0.1:18098/v1/", apiKey: "Bearer secret-test-key", defaultModel: "mock-a",
  modelMap: { MODEL_PLACEHOLDER_M408: "mock-b", MODEL_PLACEHOLDER_M409: "", MODEL_PLACEHOLDER_M410: "mock-c" } });
check("config saved, key not echoed", save.status === 200 && !save.text.includes("secret-test-key") && save.text.includes('"hasApiKey":true'));
check("config file 0600 (POSIX)", process.platform === "win32" || (fs.statSync(configFile).mode & 0o777) === 0o600);
const savedCfg = JSON.parse(fs.readFileSync(configFile, "utf8"));
check("modelMap saved, empty follows default", savedCfg.modelMap.MODEL_PLACEHOLDER_M408 === "mock-b" &&
  savedCfg.modelMap.MODEL_PLACEHOLDER_M410 === "mock-c" && !("MODEL_PLACEHOLDER_M409" in savedCfg.modelMap));

const tc = await post("/api/test-chat", { baseUrl: "http://127.0.0.1:18098/v1", model: "mock-b" });
const tcJson = JSON.parse(tc.text);
check("test-chat probes real /chat/completions", tc.status === 200 && tcJson.ok && tcJson.reply.includes("dijawab mock-b"));

const tcSse = await post("/api/test-chat", { baseUrl: "http://127.0.0.1:18098/v1", model: "mock-sse" });
check("test-chat parses SSE fallback cleanly", tcSse.status === 200 && JSON.parse(tcSse.text).reply === "OK");

const tcReason = await post("/api/test-chat", { baseUrl: "http://127.0.0.1:18098/v1", model: "mock-reason" });
check("test-chat falls back to reasoning_content when content empty", tcReason.status === 200 && JSON.parse(tcReason.text).reply === "mikir-ok");

const badMap = await post("/api/config", { baseUrl: "http://127.0.0.1:18098/v1", defaultModel: "mock-a",
  modelMap: { MODEL_PLACEHOLDER_M999: "mock-b", MODEL_PLACEHOLDER_M408: "mock-b", MODEL_PLACEHOLDER_M410: "mock-c" } });
check("unknown placeholder dropped", badMap.status === 200 && !badMap.text.includes("MODEL_PLACEHOLDER_M999"));
const badModel = await post("/api/config", { baseUrl: "http://127.0.0.1:18098/v1", defaultModel: "mock-a",
  modelMap: { MODEL_PLACEHOLDER_M408: "model pakai spasi" } });
check("model with whitespace rejected", badModel.status === 400);

const st = await (await fetch(base + "/api/status", { headers: { "x-bridge-token": adminToken } })).json();
check("status reflects config, no key", st.baseUrl.endsWith("18098/v1") && st.defaultModel === "mock-a" && !JSON.stringify(st).includes("secret-test-key"));
check("status loads modelMap + placeholders for UI", st.modelMap.MODEL_PLACEHOLDER_M408 === "mock-b" &&
  st.placeholders.length === 7 && st.placeholders[0].id === "MODEL_PLACEHOLDER_M408" && st.placeholders[0].name === "Gemini Neon Extra High");

// Cross-host API key exfiltration prevention tests (critical audit #1)
attackerHits.length = 0;
const exfilTest = await post("/api/test", { baseUrl: "http://127.0.0.1:18097/v1" });
check("cross-host /api/test blocks reuse of saved apiKey (400, zero attacker hits)",
  exfilTest.status === 400 && attackerHits.length === 0);

const exfilChat = await post("/api/test-chat", { baseUrl: "http://127.0.0.1:18097/v1", model: "mock-a" });
check("cross-host /api/test-chat blocks reuse of saved apiKey (400, zero attacker hits)",
  exfilChat.status === 400 && attackerHits.length === 0);

const exfilCfg = await post("/api/config", { baseUrl: "http://127.0.0.1:18097/v1", defaultModel: "mock-a" });
check("cross-host /api/config blocks keeping old apiKey on new host (400)",
  exfilCfg.status === 400 && JSON.parse(fs.readFileSync(configFile, "utf8")).baseUrl.endsWith("18098/v1"));

const clearKeyTest = await post("/api/test", { baseUrl: "http://127.0.0.1:18097/v1", clearApiKey: true });
check("cross-host /api/test with clearApiKey:true succeeds without sending Authorization",
  clearKeyTest.status === 200 && attackerHits.length === 1 && attackerHits[0].auth === null);

attackerHits.length = 0;
const redirBlocked = await post("/api/test", { baseUrl: "http://127.0.0.1:18098/redir" });
check("cross-host HTTP redirect blocked without hitting attacker",
  redirBlocked.status === 502 && redirBlocked.text.toLowerCase().includes("redirect") && attackerHits.length === 0);

const badAsar1 = await post("/api/app-connect", { appAsarPath: path.join(tmp, "not-asar.txt") });
const badAsar2 = await post("/api/app-connect", { appAsarPath: "\\\\.\\PhysicalDrive0" });
check("invalid appAsarPath rejected with 400", badAsar1.status === 400 && badAsar2.status === 400);

const nonLoopbackRun = spawnSync(process.execPath, ["src/server.js"], {
  cwd: fileURLToPath(new URL("..", import.meta.url)),
  env: { ...process.env, BRIDGE_HOST: "0.0.0.0", BRIDGE_PORT: "15097", BRIDGE_NO_OPEN_BROWSER: "1" },
  encoding: "utf8",
  timeout: 5000,
});
check("non-loopback BRIDGE_HOST=0.0.0.0 refused without opt-in", nonLoopbackRun.status !== 0);

const avail = await post("/v1internal:fetchAvailableModels", {});
const availJson = JSON.parse(avail.text);
check("fetchAvailableModels shows target model first in picker names",
  Object.keys(availJson.models).length === 7 && !("MODEL_PLACEHOLDER_M430" in availJson.models) &&
  availJson.models.MODEL_PLACEHOLDER_M408.displayName === "mock-b (Gemini Neon Extra High)" &&
  availJson.models.MODEL_PLACEHOLDER_M409.displayName === "mock-a (Gemini Carbon Medium)" &&
  availJson.models.MODEL_PLACEHOLDER_M410.displayName === "mock-c (Gemini Helium Medium)" &&
  availJson.models.MODEL_PLACEHOLDER_M411.displayName === "mock-a (Gemini Hydrogen Medium)" &&
  availJson.models.MODEL_PLACEHOLDER_M429.displayName === "mock-a (Claude Sonnet 5.5 Medium)");

seenModels.length = 0;
for (const [pid, expect] of [
  ["MODEL_PLACEHOLDER_M408", "mock-b"],
  ["MODEL_PLACEHOLDER_M409", "mock-a"],
  ["MODEL_PLACEHOLDER_M410", "mock-c"],
  ["gemini-4-neon-xhigh", "mock-b"],
  ["gemini-4-neon-tiered-xhigh", "mock-b"],
]) {
  const gen = await post("/v1internal:generateContent", { model: pid,
    request: { contents: [{ role: "user", parts: [{ text: "hai" }] }] } });
  check(`routing ${pid} -> ${expect}`, gen.status === 200 && gen.text.includes("dijawab " + expect));
}
check("upstream saw each mapped model (including direct alias & name fallback)", seenModels.join(",") === "mock-b,mock-a,mock-c,mock-b,mock-b");
check("status antigravity not connected yet", st.antigravity.found && !st.antigravity.connected);

const conn = await post("/api/connect", {});
const settings1 = JSON.parse(fs.readFileSync(path.join(agDir, "settings.json"), "utf8"));
check("connect sets cloudCodeUrl + keeps other settings", conn.status === 200 && settings1["jetski.cloudCodeUrl"] === "http://127.0.0.1:15098" && settings1["editor.fontSize"] === 14);
check("single clean backup created", fs.existsSync(path.join(agDir, "settings.json.ag-bridge-backup")));

const disc = await post("/api/disconnect", {});
const settings2 = JSON.parse(fs.readFileSync(path.join(agDir, "settings.json"), "utf8"));
check("disconnect removes cloudCodeUrl", disc.status === 200 && !("jetski.cloudCodeUrl" in settings2));

bridge.kill(); mock.close(); attacker.close();
fs.rmSync(tmp, { recursive: true, force: true });
console.log(fail ? `${fail} FAILURES` : "ALL UI TESTS PASSED");
process.exit(fail ? 1 : 0);
