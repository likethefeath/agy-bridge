// UI/API test: config save, test-connection, test-chat, connect/disconnect with JSONC + envStore.
import http from "node:http";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { parseJsonc, antigravityStatus, setAntigravity, openAntigravityIde } from "../src/antigravity.js";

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
const mock = http.createServer(async (req, res) => {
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
const post = async (p, body) => {
  const r = await fetch(base + p, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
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

const ui = await (await fetch(base + "/")).text();
check("UI served with buttons", ui.includes("Hubungkan ke Antigravity") && ui.includes("Tes Koneksi") && ui.includes("Tes Chat Nyata"));
check("UI has model mapping dropdowns", ui.includes("Pemetaan Model per Pilihan Antigravity") && ui.includes("Ikuti model default") && ui.includes("data-placeholder"));
check("UI says picker shows target model first", ui.includes("model tujuan tampil di depan"));

const availStock = JSON.parse((await post("/v1internal:fetchAvailableModels", {})).text);
check("fetchAvailableModels uses stock names and includes required model field",
  availStock.models.MODEL_PLACEHOLDER_M408.displayName === "Gemini Neon Extra High" &&
  availStock.models.MODEL_PLACEHOLDER_M408.model === "MODEL_PLACEHOLDER_M408" &&
  availStock.models.MODEL_PLACEHOLDER_M408.recommended === true &&
  availStock.models.MODEL_PLACEHOLDER_M429.displayName === "Claude Sonnet 5.5 Medium" &&
  availStock.models.MODEL_PLACEHOLDER_M429.model === "MODEL_PLACEHOLDER_M429");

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

const badMap = await post("/api/config", { baseUrl: "http://127.0.0.1:18098/v1", defaultModel: "mock-a",
  modelMap: { MODEL_PLACEHOLDER_M999: "mock-b", MODEL_PLACEHOLDER_M408: "mock-b", MODEL_PLACEHOLDER_M410: "mock-c" } });
check("unknown placeholder dropped", badMap.status === 200 && !badMap.text.includes("MODEL_PLACEHOLDER_M999"));
const badModel = await post("/api/config", { baseUrl: "http://127.0.0.1:18098/v1", defaultModel: "mock-a",
  modelMap: { MODEL_PLACEHOLDER_M408: "model pakai spasi" } });
check("model with whitespace rejected", badModel.status === 400);

const st = await (await fetch(base + "/api/status")).json();
check("status reflects config, no key", st.baseUrl.endsWith("18098/v1") && st.defaultModel === "mock-a" && !JSON.stringify(st).includes("secret-test-key"));
check("status loads modelMap + placeholders for UI", st.modelMap.MODEL_PLACEHOLDER_M408 === "mock-b" &&
  st.placeholders.length === 7 && st.placeholders[0].id === "MODEL_PLACEHOLDER_M408" && st.placeholders[0].name === "Gemini Neon Extra High");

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
]) {
  const gen = await post("/v1internal:generateContent", { model: pid,
    request: { contents: [{ role: "user", parts: [{ text: "hai" }] }] } });
  check(`routing ${pid} -> ${expect}`, gen.status === 200 && gen.text.includes("dijawab " + expect));
}
check("upstream saw each mapped model (including direct alias)", seenModels.join(",") === "mock-b,mock-a,mock-c,mock-b");
check("status antigravity not connected yet", st.antigravity.found && !st.antigravity.connected);

const conn = await post("/api/connect", {});
const settings1 = JSON.parse(fs.readFileSync(path.join(agDir, "settings.json"), "utf8"));
check("connect sets cloudCodeUrl + keeps other settings", conn.status === 200 && settings1["jetski.cloudCodeUrl"] === "http://127.0.0.1:15098" && settings1["editor.fontSize"] === 14);
check("single clean backup created", fs.existsSync(path.join(agDir, "settings.json.ag-bridge-backup")));

const disc = await post("/api/disconnect", {});
const settings2 = JSON.parse(fs.readFileSync(path.join(agDir, "settings.json"), "utf8"));
check("disconnect removes cloudCodeUrl", disc.status === 200 && !("jetski.cloudCodeUrl" in settings2));

bridge.kill(); mock.close();
fs.rmSync(tmp, { recursive: true, force: true });
console.log(fail ? `${fail} FAILURES` : "ALL UI TESTS PASSED");
process.exit(fail ? 1 : 0);
