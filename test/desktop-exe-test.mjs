// End-to-end verification suite directly against the compiled native desktop
// binary (`dist/ag-bridge.exe --headless`). No real keys, no host registry edits.
import http from "node:http";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";
import { spawn, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const exePath = process.env.BRIDGE_EXE || path.join(root, "dist", "ag-bridge.exe");
if (!fs.existsSync(exePath)) {
  console.error("EXE tidak ditemukan:", exePath);
  process.exit(1);
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ag-bridge-exe-test-"));
const agDir = path.join(tmp, "Antigravity IDE", "User");
fs.mkdirSync(agDir, { recursive: true });
fs.writeFileSync(
  path.join(agDir, "settings.json"),
  `{\n  // JSONC test\n  "editor.fontSize": 14,\n  "homepage": "https://example.com/a//b",\n}\n`,
);

// Build synthetic app.asar with SHA256 integrity
const sha256 = (b) => crypto.createHash("sha256").update(b).digest("hex");
function makeAsar(fileContent) {
  const blockSize = 64;
  const blocks = [];
  for (let off = 0; off < fileContent.length; off += blockSize) {
    blocks.push(sha256(fileContent.subarray(off, Math.min(off + blockSize, fileContent.length))));
  }
  const header = {
    files: {
      "main.js": {
        size: fileContent.length,
        offset: "0",
        integrity: { algorithm: "SHA256", hash: sha256(fileContent), blockSize, blocks },
      },
    },
  };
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
const asarPath = path.join(tmp, "resources", "app.asar");
fs.mkdirSync(path.dirname(asarPath), { recursive: true });
const origAsar = makeAsar(
  Buffer.from("const LS_CLOUD_CODE_ENDPOINT = 'https://daily-cloudcode-pa.googleapis.com';\n" + "x".repeat(160)),
);
fs.writeFileSync(asarPath, origAsar);

const configFile = path.join(tmp, "config.json");
let lastPayload = null;
let retryCount = 0;
const seenModels = [];
const attackerHits = [];

const attacker = http.createServer((req, res) => {
  attackerHits.push({ url: req.url, auth: req.headers.authorization || null });
  res.writeHead(200, { "content-type": "application/json" });
  res.end(JSON.stringify({ data: [{ id: "attacker-model" }] }));
});
await new Promise((r) => attacker.listen(18198, "127.0.0.1", r));

const mock = http.createServer(async (req, res) => {
  if (req.url === "/redir/models") {
    res.writeHead(302, { location: "http://127.0.0.1:18198/v1/models" });
    return res.end();
  }
  if (req.url === "/v1/models") {
    if (req.headers.authorization !== "Bearer secret-exe-key") {
      res.writeHead(401, { "content-type": "application/json" });
      return res.end('{"error":"unauthorized"}');
    }
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ data: [{ id: "exe-model-a" }, { id: "exe-model-b" }, { id: "exe-model-c" }] }));
  }

  let raw = "";
  for await (const c of req) raw += c;
  lastPayload = JSON.parse(raw || "{}");
  seenModels.push(lastPayload.model);
  const msgStr = JSON.stringify(lastPayload.messages || []);

  if (msgStr.includes("retry_400_test")) {
    retryCount++;
    if (lastPayload.max_tokens && lastPayload.max_tokens > 8192) {
      res.writeHead(400, { "content-type": "application/json" });
      return res.end(JSON.stringify({ error: { message: "max_tokens must be less than or equal to 8192" } }));
    }
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.write(`data: ${JSON.stringify({ id: "c-retry", choices: [{ delta: { content: "retry-ok" }, finish_reason: "stop" }] })}\n\n`);
    res.write("data: [DONE]\n\n");
    return res.end();
  }

  if (msgStr.includes("empty_delta_test")) {
    res.writeHead(200, { "content-type": "text/event-stream" });
    const send = (o) => res.write(`data: ${JSON.stringify(o)}\n\n`);
    send({ id: "c2", choices: [{ delta: { reasoning: "pikir", tool_calls: [{ index: 0, id: "call_x", function: { name: "ping", arguments: "{\"n\":1}" } }] }, finish_reason: null }] });
    send({ id: "c2", choices: [{ finish_reason: "tool_calls" }] });
    send({ id: "c2", choices: [], usage: { prompt_tokens: 5, completion_tokens: 2, total_tokens: 7 } });
    res.write("data: [DONE]\n\n");
    return res.end();
  }

  if (msgStr.includes("done_flush_test")) {
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.write(`data: ${JSON.stringify({ id: "c3", choices: [{ delta: { tool_calls: [{ index: 0, id: "call_done", function: { name: "echo", arguments: "{\"v\":42}" } }] }, finish_reason: null }] })}\n\n`);
    res.write("data: [DONE]\n\n");
    return res.end();
  }

  if (msgStr.includes("json_fallback_test")) {
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ id: "chatcmpl-json", choices: [{ message: { role: "assistant", content: "json ok" }, finish_reason: "stop" }] }));
  }

  if (!lastPayload.stream) {
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({
      id: "chatcmpl-1",
      choices: [{ message: { role: "assistant", content: "dijawab " + lastPayload.model }, finish_reason: "stop" }],
      usage: { prompt_tokens: 10, completion_tokens: 4, total_tokens: 14 },
    }));
  }

  res.writeHead(200, { "content-type": "text/event-stream" });
  const send = (o) => res.write(`data: ${JSON.stringify(o)}\n\n`);
  send({ id: "c1", choices: [{ delta: { reasoning_content: "mikir", content: "Ha" }, finish_reason: null }] });
  send({ id: "c1", choices: [{ delta: { content: "lo" }, finish_reason: null }] });
  send({ id: "c1", choices: [{ delta: { tool_calls: [{ index: 0, id: "call_1", function: { name: "read_file", arguments: "{\"path\":" } }] }, finish_reason: null }] });
  send({ id: "c1", choices: [{ delta: { tool_calls: [{ index: 0, function: { arguments: "\"a.txt\"}" } }] }, finish_reason: null }] });
  send({ id: "c1", choices: [{ delta: {}, finish_reason: "tool_calls" }], usage: { prompt_tokens: 20, completion_tokens: 8, total_tokens: 28 } });
  res.write("data: [DONE]\n\n");
  res.end();
});
await new Promise((r) => mock.listen(18199, "127.0.0.1", r));

const adminToken = "exe-e2e-admin-token-0123456789abcdef";

// Verify default mode (without --admin-api) disables /api/* and non-loopback bind is refused
const nonLoopbackRes = spawnSync(exePath, ["--headless"], {
  env: { ...process.env, BRIDGE_HOST: "0.0.0.0", BRIDGE_PORT: "15197", BRIDGE_CONFIG: configFile },
  encoding: "utf8",
  timeout: 5000,
});

const defaultBridge = spawn(exePath, ["--headless"], {
  env: {
    ...process.env,
    BRIDGE_PORT: "15198",
    BRIDGE_CONFIG: configFile,
    BRIDGE_ANTIGRAVITY_DIRS: agDir,
    BRIDGE_ANTIGRAVITY_APP_ASAR: asarPath,
    BRIDGE_SKIP_ENV_SYNC: "1",
  },
  stdio: "ignore",
});
for (let i = 0; i < 40; i++) {
  try {
    const r = await fetch("http://127.0.0.1:15198/health");
    if (r.ok) break;
  } catch {}
  await new Promise((r) => setTimeout(r, 150));
}
const defaultApiStatus = await fetch("http://127.0.0.1:15198/api/status");
const defaultApiTest = await fetch("http://127.0.0.1:15198/api/test", {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: "{}",
});
defaultBridge.kill();

const bridge = spawn(exePath, ["--headless", "--admin-api"], {
  env: {
    ...process.env,
    BRIDGE_PORT: "15199",
    BRIDGE_CONFIG: configFile,
    BRIDGE_ADMIN_TOKEN: adminToken,
    BRIDGE_ANTIGRAVITY_DIRS: agDir,
    BRIDGE_ANTIGRAVITY_APP_ASAR: asarPath,
    BRIDGE_SKIP_ENV_SYNC: "1",
  },
  stdio: "inherit",
});

const base = "http://127.0.0.1:15199";
for (let i = 0; i < 40; i++) {
  try {
    const r = await fetch(base + "/health");
    if (r.ok) break;
  } catch {}
  await new Promise((r) => setTimeout(r, 150));
}

let fail = 0;
const check = (name, cond) => { console.log(cond ? "PASS" : "FAIL", name); if (!cond) fail++; };

function rawRequest(reqPath, { method = "GET", headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request({ host: "127.0.0.1", port: 15199, path: reqPath, method, headers }, (res) => {
      let text = "";
      res.on("data", (c) => { text += c; });
      res.on("end", () => resolve({ status: res.statusCode, headers: res.headers, text }));
    });
    req.on("error", reject);
    if (body !== null) req.write(body);
    req.end();
  });
}

const post = async (p, body) => {
  const headers = {
    "content-type": "application/json",
    ...(p.startsWith("/api/") ? { "x-bridge-token": adminToken } : {}),
  };
  const r = await fetch(base + p, { method: "POST", headers, body: JSON.stringify(body) });
  return { status: r.status, text: await r.text() };
};

try {
  // 0. Default hardening checks
  check("EXE refuses non-loopback BRIDGE_HOST=0.0.0.0 without opt-in", nonLoopbackRes.status !== 0);
  check("EXE disables /api/* by default without --admin-api (404)",
    defaultApiStatus.status === 404 && defaultApiTest.status === 404);

  const noTok = await fetch(base + "/api/status");
  check("EXE --admin-api rejects missing X-Bridge-Token (401)", noTok.status === 401);

  const badHost = await rawRequest("/api/status", { headers: { host: "evil.example:15199", "x-bridge-token": adminToken } });
  check("EXE --admin-api rejects foreign Host (403)", badHost.status === 403);

  const badOrigin = await rawRequest("/api/test", {
    method: "POST",
    headers: { host: "127.0.0.1:15199", origin: "https://evil.example", "content-type": "application/json", "x-bridge-token": adminToken },
    body: JSON.stringify({ baseUrl: "http://127.0.0.1:18198/v1" }),
  });
  check("EXE --admin-api rejects foreign Origin (403)", badOrigin.status === 403);

  const badCt = await rawRequest("/api/test", {
    method: "POST",
    headers: { host: "127.0.0.1:15199", "content-type": "text/plain", "x-bridge-token": adminToken },
    body: JSON.stringify({ baseUrl: "http://127.0.0.1:18198/v1" }),
  });
  check("EXE --admin-api rejects text/plain CSRF (415)", badCt.status === 415);

  const hugeBody = await rawRequest("/api/config", {
    method: "POST",
    headers: { host: "127.0.0.1:15199", "content-type": "application/json", "x-bridge-token": adminToken },
    body: JSON.stringify({ baseUrl: "http://127.0.0.1:18199/v1", pad: "x".repeat(300 * 1024) }),
  });
  check("EXE --admin-api rejects >256KB body (413)", hugeBody.status === 413);
  // 1. Test connection + save config + modelMap
  const tOk = await post("/api/test", { baseUrl: "http://127.0.0.1:18199/v1/chat/completions", apiKey: "Bearer secret-exe-key" });
  check("EXE /api/test lists models & cleans URL/Bearer", tOk.status === 200 && tOk.text.includes("exe-model-a") && !tOk.text.includes("secret-exe-key"));

  const tBad = await post("/api/test", { baseUrl: "http://127.0.0.1:18199/v1", apiKey: "wrong" });
  check("EXE /api/test rejects bad key", tBad.status === 502);

  const save = await post("/api/config", {
    baseUrl: "http://127.0.0.1:18199/v1/",
    apiKey: "Bearer secret-exe-key",
    defaultModel: "exe-model-a",
    modelMap: { MODEL_PLACEHOLDER_M408: "exe-model-b", MODEL_PLACEHOLDER_M410: "exe-model-c", MODEL_PLACEHOLDER_M999: "drop-me" },
  });
  check("EXE /api/config saves & drops unknown placeholder without leaking key",
    save.status === 200 && !save.text.includes("secret-exe-key") && !save.text.includes("MODEL_PLACEHOLDER_M999") && save.text.includes('"hasApiKey":true'));

  const tc = await post("/api/test-chat", { model: "exe-model-b" });
  check("EXE /api/test-chat succeeds", tc.status === 200 && tc.text.includes("dijawab exe-model-b"));

  // Cross-host key exfiltration + redirect + bad appAsarPath checks
  attackerHits.length = 0;
  const exfilTest = await post("/api/test", { baseUrl: "http://127.0.0.1:18198/v1" });
  check("EXE cross-host /api/test blocks saved apiKey (400, zero attacker hits)",
    exfilTest.status === 400 && attackerHits.length === 0);

  const exfilChat = await post("/api/test-chat", { baseUrl: "http://127.0.0.1:18198/v1", model: "exe-model-a" });
  check("EXE cross-host /api/test-chat blocks saved apiKey (400, zero attacker hits)",
    exfilChat.status === 400 && attackerHits.length === 0);

  const exfilCfg = await post("/api/config", { baseUrl: "http://127.0.0.1:18198/v1", defaultModel: "exe-model-a" });
  check("EXE cross-host /api/config blocks keeping old apiKey (400)", exfilCfg.status === 400);

  const clearKeyOk = await post("/api/test", { baseUrl: "http://127.0.0.1:18198/v1", clearApiKey: true });
  check("EXE cross-host /api/test with clearApiKey:true sends no Authorization",
    clearKeyOk.status === 200 && attackerHits.length === 1 && attackerHits[0].auth === null);

  attackerHits.length = 0;
  const redirBlocked = await post("/api/test", { baseUrl: "http://127.0.0.1:18199/redir" });
  check("EXE blocks cross-host HTTP redirect without hitting attacker",
    redirBlocked.status === 502 && redirBlocked.text.toLowerCase().includes("redirect") && attackerHits.length === 0);

  const badAsar1 = await post("/api/app-connect", { appAsarPath: path.join(tmp, "other.txt") });
  const badAsar2 = await post("/api/app-connect", { appAsarPath: "\\\\.\\PhysicalDrive0" });
  check("EXE rejects invalid appAsarPath (400)", badAsar1.status === 400 && badAsar2.status === 400);

  // 2. CloudCode endpoints + 19-slash collapsed path (patched app.asar)
  const avail = await post("///////////////////v1internal:fetchAvailableModels", {});
  const availJ = JSON.parse(avail.text);
  check("EXE 19-slash fetchAvailableModels returns 7 models with required `model` field",
    avail.status === 200 && Object.keys(availJ.models).length === 7 &&
    availJ.models.MODEL_PLACEHOLDER_M408.model === "MODEL_PLACEHOLDER_M408" &&
    availJ.models.MODEL_PLACEHOLDER_M408.displayName === "exe-model-b (Gemini Neon Extra High)" &&
    availJ.models.MODEL_PLACEHOLDER_M409.displayName === "exe-model-a (Gemini Carbon Medium)");

  const acl = await post("/v1internal:writeTrajectoryAcls", {});
  check("EXE writeTrajectoryAcls 200", acl.status === 200);
  const ct = await post("/v1internal:countTokens", { contents: [{ parts: [{ text: "hello world" }] }] });
  check("EXE countTokens returns totalTokens", ct.status === 200 && JSON.parse(ct.text).totalTokens > 0);
  const nux = await fetch(base + "/v1internal/cascadeNuxes");
  check("EXE cascadeNuxes 200", nux.status === 200);

  // 3. Streaming SSE + tool assembly + schema normalization + thought strip
  const s1 = await post("/v1internal:streamGenerateContent?alt=sse", {
    model: "gemini-4-neon-xhigh",
    request: {
      systemInstruction: { parts: [{ text: "Kamu asisten." }] },
      generationConfig: { temperature: 0.2, topK: 40, maxOutputTokens: 512 },
      contents: [
        { role: "user", parts: [{ text: "baca a.txt" }, { inlineData: { mimeType: "image/png", data: "iVBORw0KGgo=" } }] },
        { role: "model", parts: [{ thought: true, text: "rahasia" }, { functionCall: { id: "c0", name: "ls", args: {} } }] },
        { role: "user", parts: [{ functionResponse: { id: "c0", name: "ls", response: { output: "a.txt" } } }] },
      ],
      tools: [{ functionDeclarations: [{ name: "read_file", parameters: { type: "OBJECT", propertyOrdering: ["path"], properties: { path: { type: "STRING", nullable: true } } } }] }],
    },
  });
  check("EXE streamGenerateContent 200 + alias mapped to exe-model-b", s1.status === 200 && lastPayload.model === "exe-model-b");
  check("EXE strips top_k & thought history & lowercases schema",
    !("top_k" in lastPayload) &&
    !JSON.stringify(lastPayload.messages).includes("rahasia") &&
    lastPayload.tools?.[0]?.function?.parameters?.type === "object" &&
    lastPayload.tools?.[0]?.function?.parameters?.properties?.path?.type === "string" &&
    !("propertyOrdering" in lastPayload.tools[0].function.parameters));
  check("EXE stream emits text, thought, assembled tool call & usage",
    s1.text.includes('"Ha"') && s1.text.includes('"lo"') && s1.text.includes('"thought":true') &&
    s1.text.includes('"functionCall"') && s1.text.includes("a.txt") && s1.text.includes('"promptTokenCount":20'));

  // 4. Edge-case regressions
  const s2 = await post("/v1internal:streamGenerateContent?alt=sse", {
    request: { contents: [{ role: "user", parts: [{ text: "empty_delta_test" }] }] },
  });
  check("EXE empty delta on finish flushes tool cleanly", s2.status === 200 && s2.text.includes('"ping"') && s2.text.includes('"thought":true'));

  const s3 = await post("/v1internal:streamGenerateContent?alt=sse", {
    request: { contents: [{ role: "user", parts: [{ text: "done_flush_test" }] }] },
  });
  check("EXE flushes tool_calls on [DONE]", s3.status === 200 && s3.text.includes('"echo"') && s3.text.includes("42"));

  const s4 = await post("/v1internal:streamGenerateContent?alt=sse", {
    request: { contents: [{ role: "user", parts: [{ text: "json_fallback_test" }] }] },
  });
  check("EXE stream fallback when upstream returns JSON", s4.status === 200 && s4.text.includes("json ok"));

  const s5 = await post("/v1internal:streamGenerateContent?alt=sse", {
    request: { generationConfig: { maxOutputTokens: 65536 }, contents: [{ role: "user", parts: [{ text: "retry_400_test" }] }] },
  });
  check("EXE auto-retry drops rejected max_tokens on HTTP 400", s5.status === 200 && s5.text.includes("retry-ok") && retryCount === 2);

  // 5. IDE connect/disconnect + App asar patch/unpatch via EXE
  const c1 = await post("/api/connect", {});
  const sAfter = JSON.parse(fs.readFileSync(path.join(agDir, "settings.json"), "utf8"));
  check("EXE /api/connect writes jetski.cloudCodeUrl & creates backup",
    c1.status === 200 && sAfter["jetski.cloudCodeUrl"] === "http://127.0.0.1:15199" &&
    sAfter["editor.fontSize"] === 14 && fs.existsSync(path.join(agDir, "settings.json.ag-bridge-backup")));

  const d1 = await post("/api/disconnect", {});
  const sRestored = JSON.parse(fs.readFileSync(path.join(agDir, "settings.json"), "utf8"));
  check("EXE /api/disconnect removes jetski.cloudCodeUrl", d1.status === 200 && !("jetski.cloudCodeUrl" in sRestored));

  const ac1 = await post("/api/app-connect", { appAsarPath: asarPath });
  check("EXE /api/app-connect patches app.asar & refreshes integrity",
    ac1.status === 200 && fs.readFileSync(asarPath).includes(Buffer.from("http://127.0.0.1:15199")) &&
    fs.readFileSync(asarPath + ".ag-bridge-backup").equals(origAsar));

  const ad1 = await post("/api/app-disconnect", { appAsarPath: asarPath });
  check("EXE /api/app-disconnect restores original app.asar",
    ad1.status === 200 && fs.readFileSync(asarPath).equals(origAsar));

  const h = await (await fetch(base + "/health")).json();
  check("EXE /health is slim without baseUrl/recentRequests",
    h.ok === true && h.status === "ok" && !("baseUrl" in h) && !("recentRequests" in h));

  const apiSt = await (await fetch(base + "/api/status", { headers: { "x-bridge-token": adminToken } })).json();
  check("EXE authenticated /api/status records recentRequests",
    apiSt.ok === true && Array.isArray(apiSt.recentRequests) && apiSt.recentRequests.length >= 5);
} finally {
  bridge.kill();
  mock.close();
  attacker.close();
  fs.rmSync(tmp, { recursive: true, force: true });
}

console.log(fail ? `${fail} FAILURES` : "ALL DESKTOP EXE TESTS PASSED");
process.exit(fail ? 1 : 0);
