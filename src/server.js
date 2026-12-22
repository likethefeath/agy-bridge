#!/usr/bin/env node
// AGY Bridge (clean-room): Antigravity CloudCode/Gemini <-> any OpenAI-compatible endpoint.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { geminiToOpenAI, openAIChunkToGemini, openAIToGemini } from "./convert.js";
import { antigravityStatus, openAntigravityApp, openAntigravityIde, setAntigravity } from "./antigravity.js";
import { appStatus, setAntigravityApp, validateAppAsarPath } from "./app-patch.js";

// Node SEA (single executable) support: when running as ag-bridge.exe the
// script lives inside the binary, so writable files (config.json,
// last_payload.json) must sit next to the executable, and the UI is read
// from the embedded SEA asset instead of public/index.html on disk.
// node:sea only exists on Node >= 20.12/21.7, hence the guarded require so
// plain `node src/server.js` keeps working on older Node too.
let sea = null;
try { sea = createRequire(import.meta.url)("node:sea"); } catch {}
const isSea = Boolean(sea && typeof sea.isSea === "function" && sea.isSea());
const root = isSea
  ? path.dirname(process.execPath)
  : path.dirname(path.dirname(fileURLToPath(import.meta.url)));

let uiHtmlCache = null;
function loadUiHtml() {
  if (uiHtmlCache) return uiHtmlCache;
  if (isSea) {
    try { uiHtmlCache = sea.getAsset("index.html", "utf8"); return uiHtmlCache; } catch {}
  }
  // Non-SEA: re-read from disk each time so UI edits show without restart.
  return fs.readFileSync(path.join(root, "public", "index.html"), "utf8");
}

function openBrowser(url) {
  try {
    const [cmd, args] = process.platform === "win32"
      ? ["cmd", ["/c", "start", "", url]]
      : process.platform === "darwin" ? ["open", [url]] : ["xdg-open", [url]];
    const child = spawn(cmd, args, { detached: true, stdio: "ignore", windowsHide: true });
    child.on("error", () => {});
    child.unref();
  } catch {}
}

function cleanBaseUrl(v) {
  return String(v || "").trim().replace(/\/+$/, "").replace(/\/chat\/completions$/i, "");
}
function cleanApiKey(v) {
  return String(v || "").trim().replace(/^Bearer\s+/i, "");
}

function loadConfig() {
  const file = process.env.BRIDGE_CONFIG || path.join(root, "config.json");
  let cfg = {};
  if (fs.existsSync(file)) {
    try {
      const raw = fs.readFileSync(file, "utf8").replace(/^\uFEFF/, "").trim();
      if (raw) cfg = JSON.parse(raw);
    } catch (e) {
      console.warn("Peringatan: config.json rusak/tidak valid, pakai default:", e.message);
    }
  }
  return {
    host: process.env.BRIDGE_HOST || cfg.host || "127.0.0.1",
    port: Number(process.env.BRIDGE_PORT || cfg.port || 50999),
    baseUrl: cleanBaseUrl(process.env.BRIDGE_BASE_URL || cfg.baseUrl || ""),
    apiKey: cleanApiKey(process.env.BRIDGE_API_KEY || cfg.apiKey || ""),
    defaultModel: String(process.env.BRIDGE_MODEL || cfg.defaultModel || "").trim(),
    modelMap: cfg.modelMap && typeof cfg.modelMap === "object" && !Array.isArray(cfg.modelMap) ? cfg.modelMap : {},
    debug: process.env.AGY_DEBUG_PAYLOAD === "1" || cfg.debug === true,
  };
}
let cfg = loadConfig();
let lastActivityMs = 0;
const recentRequests = [];
function recordRequest(entry) {
  recentRequests.unshift({ ts: new Date().toISOString(), ...entry });
  if (recentRequests.length > 25) recentRequests.length = 25;
}

// Antigravity picker catalog: the models shown in Antigravity's dropdown.
// Each entry includes its required `model` field in fetchAvailableModels so
// modern agy.exe (>=1.6) resolves the plan executor without failing.
const PLACEHOLDERS = {
  MODEL_PLACEHOLDER_M408: "Gemini Neon Extra High",
  MODEL_PLACEHOLDER_M409: "Gemini Carbon Medium",
  MODEL_PLACEHOLDER_M410: "Gemini Helium Medium",
  MODEL_PLACEHOLDER_M411: "Gemini Hydrogen Medium",
  MODEL_PLACEHOLDER_M420: "Orchestrator Gemini Neon Extra High",
  MODEL_PLACEHOLDER_M421: "Claude Opus 5.5 Medium",
  MODEL_PLACEHOLDER_M429: "Claude Sonnet 5.5 Medium",
};

// Cross-aliases so requests using direct agy model ids still match modelMap.
const MODEL_ALIASES = {
  "gemini-4-neon-xhigh": "MODEL_PLACEHOLDER_M408",
  "gemini-4-neon-high": "MODEL_PLACEHOLDER_M408",
  "gemini-4-neon-medium": "MODEL_PLACEHOLDER_M408",
  "gemini-4-neon-low": "MODEL_PLACEHOLDER_M408",
  "gemini-4-carbon-medium": "MODEL_PLACEHOLDER_M409",
  "gemini-4-carbon-high": "MODEL_PLACEHOLDER_M409",
  "gemini-4-carbon-low": "MODEL_PLACEHOLDER_M409",
  "gemini-helium-medium": "MODEL_PLACEHOLDER_M410",
  "gemini-helium-high": "MODEL_PLACEHOLDER_M410",
  "gemini-helium-xhigh": "MODEL_PLACEHOLDER_M410",
  "gemini-helium-low": "MODEL_PLACEHOLDER_M410",
  "gemini-4-hydrogen-medium": "MODEL_PLACEHOLDER_M411",
  "gemini-4-hydrogen-high": "MODEL_PLACEHOLDER_M411",
  "gemini-4-hydrogen-xhigh": "MODEL_PLACEHOLDER_M411",
  "gemini-4-hydrogen-low": "MODEL_PLACEHOLDER_M411",
  "gemini-pro-orchestrator-neon": "MODEL_PLACEHOLDER_M420",
  "gemini-pro-orchestrator": "MODEL_PLACEHOLDER_M420",
  "claude-opus-5-5-medium": "MODEL_PLACEHOLDER_M421",
  "claude-opus-5-5-high": "MODEL_PLACEHOLDER_M421",
  "claude-opus-5-5-low": "MODEL_PLACEHOLDER_M421",
  "claude-sonnet-5-5-medium": "MODEL_PLACEHOLDER_M429",
  "claude-sonnet-5-5-high": "MODEL_PLACEHOLDER_M429",
  "claude-sonnet-5-5-low": "MODEL_PLACEHOLDER_M429",
};

const configFile = process.env.BRIDGE_CONFIG || path.join(root, "config.json");
const ALLOW_NON_LOOPBACK = process.env.BRIDGE_ALLOW_NON_LOOPBACK === "1";
const ADMIN_TOKEN = (process.env.BRIDGE_ADMIN_TOKEN || "").trim() || crypto.randomBytes(24).toString("hex");
const MAX_API_BODY_BYTES = 256 * 1024;
const MAX_PROXY_BODY_BYTES = 64 * 1024 * 1024;
const MAX_UPSTREAM_REDIRECTS = 3;
const log = (...a) => console.log(new Date().toISOString(), ...a);

function isLoopbackHost(host) {
  const h = String(host || "").trim().toLowerCase().replace(/^\[|\]$/g, "");
  return h === "127.0.0.1" || h === "localhost" || h === "::1" || /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(h);
}

function urlOrigin(v) {
  try {
    const cleaned = cleanBaseUrl(v);
    if (!cleaned) return null;
    return new URL(cleaned).origin.toLowerCase();
  } catch {
    return null;
  }
}

function sameUrlOrigin(a, b) {
  const oa = urlOrigin(a);
  const ob = urlOrigin(b);
  return Boolean(oa && ob && oa === ob);
}

function resolveApiKeyForTarget(targetBaseUrl, body) {
  const provided = body && typeof body.apiKey === "string" ? cleanApiKey(body.apiKey) : "";
  if (provided) return { ok: true, key: provided };
  if (body && body.clearApiKey === true) return { ok: true, key: "" };
  if (!cfg.apiKey) return { ok: true, key: "" };
  if (cfg.baseUrl && sameUrlOrigin(targetBaseUrl, cfg.baseUrl)) {
    return { ok: true, key: cfg.apiKey };
  }
  const oldOrigin = urlOrigin(cfg.baseUrl) || "(belum diatur)";
  const newOrigin = urlOrigin(targetBaseUrl) || targetBaseUrl;
  return {
    ok: false,
    message: `Host Base URL berubah (${oldOrigin} -> ${newOrigin}). Demi keamanan, API key tersimpan tidak akan dikirim ke host berbeda. Masukkan API key baru untuk host ini, atau aktifkan opsi tanpa API key.`,
  };
}

function isAllowedHostHeader(req) {
  if (ALLOW_NON_LOOPBACK) return true;
  const h = String(req.headers.host || "").trim().toLowerCase();
  const port = cfg.port;
  return h === `127.0.0.1:${port}` || h === `localhost:${port}` || h === `[::1]:${port}`;
}

function isAllowedOriginAndFetchSite(req) {
  const secSite = String(req.headers["sec-fetch-site"] || "").trim().toLowerCase();
  if (secSite && secSite !== "same-origin" && secSite !== "none") return false;
  const origin = String(req.headers.origin || "").trim();
  if (!origin) return true;
  const lower = origin.toLowerCase();
  if (ALLOW_NON_LOOPBACK) {
    const host = String(req.headers.host || "").trim().toLowerCase();
    return Boolean(host) && (lower === `http://${host}` || lower === `https://${host}`);
  }
  const port = cfg.port;
  return lower === `http://127.0.0.1:${port}` || lower === `http://localhost:${port}` || lower === `http://[::1]:${port}`;
}

function hasValidAdminToken(req) {
  const got = String(req.headers["x-bridge-token"] || "").trim();
  if (!got) return false;
  const a = Buffer.from(got, "utf8");
  const b = Buffer.from(ADMIN_TOKEN, "utf8");
  return a.length === b.length && crypto.timingSafeEqual(a, b);
}

function hasJsonContentType(req) {
  const ct = String(req.headers["content-type"] || "").split(";")[0].trim().toLowerCase();
  return ct === "application/json";
}

function renderUiHtmlWithToken() {
  const html = loadUiHtml();
  const meta = `<meta name="ag-bridge-token" content="${ADMIN_TOKEN}">`;
  return html.includes("</head>") ? html.replace("</head>", `${meta}\n</head>`) : `${meta}\n${html}`;
}

function isAllowedRedirectTarget(origUrl, nextUrl) {
  if (!["http:", "https:"].includes(nextUrl.protocol)) return false;
  if (origUrl.protocol === "https:" && nextUrl.protocol !== "https:") return false;
  if (origUrl.hostname.toLowerCase() !== nextUrl.hostname.toLowerCase()) return false;
  if (origUrl.port === nextUrl.port) return true;
  // Allow standard http -> https upgrade on the same host (default ports).
  const origDefaultPort = !origUrl.port || origUrl.port === (origUrl.protocol === "https:" ? "443" : "80");
  const nextDefaultPort = !nextUrl.port || nextUrl.port === (nextUrl.protocol === "https:" ? "443" : "80");
  return origUrl.protocol === "http:" && nextUrl.protocol === "https:" && origDefaultPort && nextDefaultPort;
}

async function safeFetch(url, options = {}) {
  const initialUrl = new URL(url);
  let currentUrl = initialUrl;
  let currentOpts = { ...options, redirect: "manual" };
  for (let hops = 0; hops <= MAX_UPSTREAM_REDIRECTS; hops++) {
    const resp = await fetch(currentUrl.toString(), currentOpts);
    if (![301, 302, 303, 307, 308].includes(resp.status)) return resp;
    const loc = resp.headers.get("location");
    if (!loc) return resp;
    let nextUrl;
    try { nextUrl = new URL(loc, currentUrl); }
    catch { throw new Error(`Redirect Location tidak valid (${resp.status})`); }
    if (!isAllowedRedirectTarget(initialUrl, nextUrl)) {
      try { await resp.body?.cancel(); } catch {}
      throw new Error(`Redirect lintas host (HTTP ${resp.status}) ke ${nextUrl.origin} diblokir demi keamanan — gunakan URL tujuan langsung di Base URL.`);
    }
    if (hops === MAX_UPSTREAM_REDIRECTS) {
      try { await resp.body?.cancel(); } catch {}
      throw new Error("Terlalu banyak redirect dari upstream.");
    }
    try { await resp.body?.cancel(); } catch {}
    if (resp.status === 303 && currentOpts.method && currentOpts.method !== "GET" && currentOpts.method !== "HEAD") {
      currentOpts = { ...currentOpts, method: "GET", body: undefined };
    }
    currentUrl = nextUrl;
  }
}

class BodyTooLargeError extends Error {
  constructor(limit) {
    super(`Ukuran body melebihi batas (${Math.round(limit / 1024)} KB).`);
    this.name = "BodyTooLargeError";
  }
}

async function readBodyBuffer(req, maxBytes) {
  const chunks = [];
  let total = 0;
  for await (const c of req) {
    const buf = Buffer.isBuffer(c) ? c : Buffer.from(c);
    total += buf.length;
    if (total > maxBytes) throw new BodyTooLargeError(maxBytes);
    chunks.push(buf);
  }
  return Buffer.concat(chunks);
}

function formatFetchErr(e) {
  if (!e) return "unknown error";
  const parts = [];
  let cur = e;
  let depth = 0;
  while (cur && depth < 6) {
    const msg = cur.name === "TimeoutError"
      ? "timeout menunggu respons server"
      : String(cur.message || cur.code || cur).trim();
    const extra = cur.code && !msg.includes(cur.code) ? ` (${cur.code})` : "";
    const entry = msg + extra;
    if (entry && parts[parts.length - 1] !== entry) parts.push(entry);
    cur = cur.cause;
    depth++;
  }
  return parts.join(": ") || String(e);
}

function extractTestChatReply(text) {
  const trimmed = String(text || "").trim();
  if (!trimmed) return "";
  try {
    const j = JSON.parse(trimmed);
    const msg = j.choices?.[0]?.message;
    const direct = [msg?.content, msg?.reasoning_content, msg?.reasoning, msg?.reasoning_text]
      .map((v) => (typeof v === "string" ? v.trim() : ""))
      .find(Boolean);
    if (direct) return direct;
  } catch {}
  let sseText = "";
  let sseReason = "";
  for (const rawLine of trimmed.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line.startsWith("data:")) continue;
    const payload = line.slice(5).trim();
    if (!payload || payload === "[DONE]") continue;
    try {
      const chunk = JSON.parse(payload);
      const delta = chunk.choices?.[0]?.delta;
      if (typeof delta?.content === "string") sseText += delta.content;
      const r = delta?.reasoning_content || delta?.reasoning || delta?.reasoning_text;
      if (typeof r === "string") sseReason += r;
    } catch {}
  }
  const combined = (sseText.trim() || sseReason.trim());
  if (combined) return combined;
  return trimmed.slice(0, 120);
}

function resolveModel(requested) {
  if (requested) {
    const raw = String(requested).trim();
    if (cfg.modelMap[raw]) return cfg.modelMap[raw];
    const shortId = raw.split("/").pop();
    if (shortId && cfg.modelMap[shortId]) return cfg.modelMap[shortId];
    const alias = shortId && MODEL_ALIASES[shortId];
    if (alias && cfg.modelMap[alias]) return cfg.modelMap[alias];
    const byName = shortId && mappedForName(shortId);
    if (byName) return byName;
  }
  if (cfg.defaultModel) return cfg.defaultModel;
  return requested || "default";
}

function httpToGrpcStatus(code) {
  if (code === 400) return "INVALID_ARGUMENT";
  if (code === 401) return "UNAUTHENTICATED";
  if (code === 403) return "PERMISSION_DENIED";
  if (code === 404) return "NOT_FOUND";
  if (code === 429) return "RESOURCE_EXHAUSTED";
  if (code === 502 || code === 503 || code === 504) return "UNAVAILABLE";
  return "INTERNAL";
}

async function postUpstreamChat(payload, signal) {
  return safeFetch(`${cfg.baseUrl}/chat/completions`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      "accept-encoding": "identity",
      "user-agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
      ...(cfg.apiKey ? { authorization: `Bearer ${cfg.apiKey}` } : {}),
    },
    body: JSON.stringify(payload),
    signal,
  });
}

async function handleGenerate(req, res, stream, requestedModel) {
  const startedAt = Date.now();
  let rawBuf;
  try { rawBuf = await readBodyBuffer(req, MAX_PROXY_BODY_BYTES); }
  catch (e) {
    if (e instanceof BodyTooLargeError) {
      return json(res, 413, { error: { code: 413, message: e.message, status: "INVALID_ARGUMENT" } });
    }
    return json(res, 400, { error: { code: 400, message: "gagal membaca body", status: "INVALID_ARGUMENT" } });
  }
  let body;
  try { body = JSON.parse(rawBuf.toString("utf8") || "{}"); } catch { return json(res, 400, { error: { code: 400, message: "invalid JSON", status: "INVALID_ARGUMENT" } }); }
  const reqModel = body.model || requestedModel || "";
  const model = resolveModel(reqModel);
  if (cfg.debug) fs.writeFileSync(path.join(root, "last_payload.json"), JSON.stringify({ requestedModel: reqModel, model, body }, null, 2));
  const payload = geminiToOpenAI(body, model);
  payload.stream = stream;
  if (!stream) delete payload.stream_options;
  log(`${stream ? "streamGenerateContent" : "generateContent"} ${reqModel || "-"} -> ${cfg.baseUrl}/chat/completions model=${model}`);

  const ac = new AbortController();
  const onResClose = () => { if (!res.writableEnded) ac.abort(); };
  res.on("close", onResClose);

  let upstream;
  try {
    upstream = await postUpstreamChat(payload, ac.signal);
  } catch (e) {
    res.off("close", onResClose);
    if (ac.signal.aborted) return;
    const errMsg = formatFetchErr(e);
    recordRequest({ requestedModel: reqModel, targetModel: model, stream, status: 502, latencyMs: Date.now() - startedAt, error: errMsg });
    return json(res, 502, { error: { code: 502, message: `upstream unreachable: ${errMsg}`, status: "UNAVAILABLE" } });
  }

  // Auto-retry once on HTTP 400/422 if upstream rejected optional Gemini-derived
  // params like high max_tokens (65536) or stream_options.
  if (!upstream.ok && (upstream.status === 400 || upstream.status === 422)) {
    const errText = await upstream.text();
    const retryPayload = { ...payload };
    let shouldRetry = false;
    if (retryPayload.max_tokens !== undefined && /max_tokens|max_completion_tokens|context.?length|exceed|less than|range/i.test(errText)) {
      delete retryPayload.max_tokens;
      shouldRetry = true;
    }
    if (retryPayload.stream_options !== undefined && /stream_options|unrecognized|unknown|extra_forbidden|not permitted/i.test(errText)) {
      delete retryPayload.stream_options;
      shouldRetry = true;
    }
    if (shouldRetry) {
      log("retrying upstream without rejected optional params (max_tokens/stream_options)");
      try {
        upstream = await postUpstreamChat(retryPayload, ac.signal);
      } catch (e) {
        res.off("close", onResClose);
        if (ac.signal.aborted) return;
        recordRequest({ requestedModel: reqModel, targetModel: model, stream, status: 502, latencyMs: Date.now() - startedAt, error: e.message });
        return json(res, 502, { error: { code: 502, message: `upstream unreachable: ${e.message}`, status: "UNAVAILABLE" } });
      }
    } else {
      res.off("close", onResClose);
      log("upstream error", upstream.status, errText.slice(0, 300));
      recordRequest({ requestedModel: reqModel, targetModel: model, stream, status: upstream.status, latencyMs: Date.now() - startedAt, error: errText.slice(0, 200) });
      return json(res, upstream.status, { error: { code: upstream.status, message: errText.slice(0, 2000), status: httpToGrpcStatus(upstream.status) } });
    }
  }

  if (!upstream.ok) {
    res.off("close", onResClose);
    const text = await upstream.text();
    log("upstream error", upstream.status, text.slice(0, 300));
    recordRequest({ requestedModel: reqModel, targetModel: model, stream, status: upstream.status, latencyMs: Date.now() - startedAt, error: text.slice(0, 200) });
    return json(res, upstream.status, { error: { code: upstream.status, message: text.slice(0, 2000), status: httpToGrpcStatus(upstream.status) } });
  }

  const upstreamCt = (upstream.headers.get("content-type") || "").toLowerCase();
  if (!stream || upstreamCt.includes("application/json")) {
    res.off("close", onResClose);
    let data;
    try { data = await upstream.json(); }
    catch (e) {
      recordRequest({ requestedModel: reqModel, targetModel: model, stream, status: 502, latencyMs: Date.now() - startedAt, error: `invalid upstream JSON: ${e.message}` });
      return json(res, 502, { error: { code: 502, message: `upstream returned invalid JSON: ${e.message}`, status: "UNAVAILABLE" } });
    }
    recordRequest({ requestedModel: reqModel, targetModel: model, stream, status: 200, latencyMs: Date.now() - startedAt, error: null });
    if (!stream) return json(res, 200, wrap(data, model, body));
    res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache", connection: "keep-alive" });
    res.write(`data: ${JSON.stringify(wrap(data, model, body))}\n\n`);
    return res.end();
  }

  // SSE passthrough with conversion. Antigravity expects `data: {json}` lines.
  res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache", connection: "keep-alive", "x-accel-buffering": "no" });
  const reader = upstream.body.getReader();
  const dec = new TextDecoder();
  let buf = "";
  const toolBuf = new Map();
  let syntheticToolSeq = 0;

  const flushTools = () => {
    if (!toolBuf.size) return [];
    const calls = [...toolBuf.values()].map((t) => ({ id: t.id, function: { name: t.name, arguments: t.args } }));
    toolBuf.clear();
    return calls;
  };
  const writeGemini = (g) => {
    if (res.destroyed || res.writableEnded) return;
    const cand = g.candidates?.[0];
    if (!cand?.content?.parts?.length && !cand?.finishReason && !g.usageMetadata) return;
    res.write(`data: ${JSON.stringify(wrap(g, model, body, true))}\n\n`);
  };
  const processLine = (rawLine) => {
    const line = rawLine.trim();
    if (!line.startsWith("data:")) return;
    const data = line.slice(5).trim();
    if (!data) return;
    if (data === "[DONE]") {
      if (toolBuf.size) {
        writeGemini(openAIChunkToGemini({ choices: [{ delta: { tool_calls: flushTools() }, finish_reason: "tool_calls" }] }, model));
      }
      return;
    }
    let chunk;
    try { chunk = JSON.parse(data); } catch { return; }
    const choice = chunk.choices?.[0];
    if (choice?.delta?.tool_calls) {
      for (const tc of choice.delta.tool_calls) {
        let key = tc.index !== undefined && tc.index !== null ? tc.index : (tc.id || 0);
        const existing = toolBuf.get(key);
        if (existing && tc.id && existing.id && tc.id !== existing.id) {
          key = `${key}_${tc.id}_${syntheticToolSeq++}`;
        }
        const cur = toolBuf.get(key) || { id: tc.id, name: "", args: "" };
        if (tc.id) cur.id = tc.id;
        if (tc.function?.name) cur.name += tc.function.name;
        if (tc.function?.arguments) cur.args += tc.function.arguments;
        toolBuf.set(key, cur);
      }
      choice.delta.tool_calls = [];
    }
    if (choice?.finish_reason && toolBuf.size) {
      if (!choice.delta) choice.delta = {};
      choice.delta.tool_calls = flushTools();
    }
    writeGemini(openAIChunkToGemini(chunk, model));
  };

  let streamErr = null;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      buf += dec.decode(value, { stream: true });
      let i;
      while ((i = buf.indexOf("\n")) >= 0) {
        const line = buf.slice(0, i);
        buf = buf.slice(i + 1);
        processLine(line);
      }
    }
    buf += dec.decode();
    if (buf.trim()) processLine(buf);
    if (toolBuf.size) {
      writeGemini(openAIChunkToGemini({ choices: [{ delta: { tool_calls: flushTools() }, finish_reason: "tool_calls" }] }, model));
    }
  } catch (e) {
    if (!ac.signal.aborted) {
      streamErr = e.message;
      log("stream error", e.message);
    }
  } finally {
    res.off("close", onResClose);
    recordRequest({ requestedModel: reqModel, targetModel: model, stream, status: streamErr ? 502 : 200, latencyMs: Date.now() - startedAt, error: streamErr });
    if (!res.writableEnded) res.end();
  }
}

function wrap(gemini, model, reqBody, alreadyGemini = false) {
  const g = alreadyGemini ? gemini : openAIToGemini(gemini, model);
  // CloudCode wrapper used by Antigravity: { response: {...} }
  return reqBody?.request ? { response: g } : g;
}
function json(res, code, obj) {
  res.writeHead(code, { "content-type": "application/json" });
  res.end(JSON.stringify(obj));
}

async function readJson(req, maxBytes = MAX_API_BODY_BYTES) {
  const buf = await readBodyBuffer(req, maxBytes);
  const raw = buf.toString("utf8");
  return raw ? JSON.parse(raw) : {};
}

function healthStatus() {
  return {
    ok: true,
    status: "ok",
    version: "0.1.2",
    service: "ag-bridge",
  };
}

function publicStatus() {
  return {
    ok: true,
    status: "ok",
    version: "0.1.2",
    mode: "custom",
    service: "ag-bridge",
    baseUrl: cfg.baseUrl,
    defaultModel: cfg.defaultModel || null,
    modelMap: { ...cfg.modelMap },
    placeholders: Object.entries(PLACEHOLDERS).map(([id, name]) => ({ id, name })),
    port: cfg.port,
    configFile,
    hasApiKey: Boolean(cfg.apiKey),
    activity_ms: lastActivityMs ? Date.now() - lastActivityMs : null,
    recentRequests: recentRequests.slice(0, 15),
    antigravity: antigravityStatus(cfg.port),
    app: appStatus(cfg.port),
  };
}

// Validate a modelMap from the UI: known placeholders only, model ids are
// single tokens (no whitespace/control chars). Empty value = follow default.
function validateModelMap(v) {
  if (v === undefined) return cfg.modelMap;
  if (!v || typeof v !== "object" || Array.isArray(v)) throw new Error("modelMap harus berupa objek");
  const out = {};
  for (const [pid, model] of Object.entries(v)) {
    // Drop mappings for placeholders no longer in the catalog (old configs).
    if (!(pid in PLACEHOLDERS)) continue;
    const m = String(model ?? "").trim();
    if (!m) continue;
    if (m.length > 256 || /[\s\u0000-\u001f\u007f]/.test(m)) {
      throw new Error(`Nama model tidak valid untuk ${PLACEHOLDERS[pid]}: ${m.slice(0, 80)}`);
    }
    out[pid] = m;
  }
  return out;
}

function validateBaseUrl(v) {
  const cleaned = cleanBaseUrl(v);
  const u = new URL(cleaned);
  if (!["http:", "https:"].includes(u.protocol)) throw new Error("Base URL harus http:// atau https://");
  return cleaned;
}

async function handleApi(req, res, p) {
  if (!isAllowedHostHeader(req)) {
    return json(res, 403, { error: { message: "Host header tidak diizinkan." } });
  }
  if (!isAllowedOriginAndFetchSite(req)) {
    return json(res, 403, { error: { message: "Request lintas situs ditolak." } });
  }
  if (!hasValidAdminToken(req)) {
    return json(res, 401, { error: { message: "Token admin tidak valid atau hilang. Muat ulang halaman UI." } });
  }
  if (p === "/api/status" && req.method === "GET") return json(res, 200, publicStatus());
  if (req.method !== "POST") return json(res, 405, { error: { message: "method not allowed" } });
  if (!hasJsonContentType(req)) {
    return json(res, 415, { error: { message: "Content-Type harus application/json." } });
  }
  let body;
  try {
    body = await readJson(req, MAX_API_BODY_BYTES);
  } catch (e) {
    if (e instanceof BodyTooLargeError) return json(res, 413, { error: { message: e.message } });
    return json(res, 400, { error: { message: "invalid JSON" } });
  }
  if (p === "/api/config") {
    let baseUrl;
    try { baseUrl = validateBaseUrl(String(body.baseUrl || "").trim()); }
    catch { return json(res, 400, { error: { message: "Base URL tidak valid. Gunakan URL http:// atau https:// yang valid." } }); }
    const keyRes = resolveApiKeyForTarget(baseUrl, body);
    if (!keyRes.ok) return json(res, 400, { error: { message: keyRes.message } });
    let modelMap;
    try { modelMap = validateModelMap(body.modelMap); }
    catch (e) { return json(res, 400, { error: { message: e.message } }); }
    const defaultModel = String(body.defaultModel || "").trim();
    if (defaultModel && (defaultModel.length > 256 || /[\s\u0000-\u001f\u007f]/.test(defaultModel))) {
      return json(res, 400, { error: { message: "Nama model default tidak valid (tanpa spasi)." } });
    }
    const next = {
      host: "127.0.0.1",
      port: cfg.port,
      baseUrl,
      apiKey: keyRes.key,
      defaultModel,
      modelMap,
      debug: cfg.debug,
    };
    fs.writeFileSync(configFile, JSON.stringify(next, null, 2) + "\n", { mode: 0o600 });
    try { fs.chmodSync(configFile, 0o600); } catch {}
    cfg = { ...cfg, baseUrl: next.baseUrl, apiKey: next.apiKey, defaultModel: next.defaultModel, modelMap: next.modelMap };
    log("config disimpan dari UI ->", cfg.baseUrl, "model=" + (cfg.defaultModel || "-"),
      "modelMap=" + Object.keys(cfg.modelMap).length);
    return json(res, 200, publicStatus());
  }
  if (p === "/api/test") {
    let baseUrl;
    try { baseUrl = validateBaseUrl(String(body.baseUrl || cfg.baseUrl).trim()); }
    catch { return json(res, 400, { error: { message: "Base URL tidak valid." } }); }
    const keyRes = resolveApiKeyForTarget(baseUrl, body);
    if (!keyRes.ok) return json(res, 400, { error: { message: keyRes.message } });
    const key = keyRes.key;
    let r;
    try {
      r = await safeFetch(`${baseUrl}/models`, {
        headers: {
          "user-agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
          "accept-encoding": "identity",
          ...(key ? { authorization: `Bearer ${key}` } : {}),
        },
        signal: AbortSignal.timeout(20000),
      });
    } catch (e) { return json(res, 502, { error: { message: `Tidak bisa menjangkau endpoint: ${formatFetchErr(e)}` } }); }
    const text = await r.text();
    if (!r.ok) return json(res, 502, { error: { message: `Endpoint menolak (HTTP ${r.status}). Periksa Base URL dan API key. ${text.slice(0, 300)}` } });
    let models = [];
    try {
      // No small cap: 9Router alone lists 600+ models. Dedupe + sort so the
      // UI datalist filter stays usable.
      models = [...new Set((JSON.parse(text).data || []).map((m) => m.id).filter(Boolean))]
        .sort((a, b) => a.localeCompare(b)).slice(0, 10000);
    } catch {}
    return json(res, 200, { ok: true, models });
  }
  if (p === "/api/test-chat") {
    let baseUrl;
    try { baseUrl = validateBaseUrl(String(body.baseUrl || cfg.baseUrl).trim()); }
    catch { return json(res, 400, { error: { message: "Base URL tidak valid." } }); }
    const keyRes = resolveApiKeyForTarget(baseUrl, body);
    if (!keyRes.ok) return json(res, 400, { error: { message: keyRes.message } });
    const key = keyRes.key;
    const model = String(body.model || body.defaultModel || cfg.defaultModel || Object.values(cfg.modelMap)[0] || "").trim();
    if (!model) return json(res, 400, { error: { message: "Isi nama Model terlebih dahulu sebelum Tes Chat." } });
    const started = Date.now();
    let r;
    try {
      r = await safeFetch(`${baseUrl}/chat/completions`, {
        method: "POST",
        headers: {
          "content-type": "application/json",
          "accept-encoding": "identity",
          "user-agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
          connection: "close",
          ...(key ? { authorization: `Bearer ${key}` } : {}),
        },
        body: JSON.stringify({
          model,
          messages: [{ role: "user", content: "Reply with OK only." }],
          max_tokens: 32,
          stream: false,
        }),
        signal: AbortSignal.timeout(120000),
      });
    } catch (e) {
      return json(res, 502, { error: { message: `Gagal menghubungi /chat/completions: ${formatFetchErr(e)}` } });
    }
    const text = await r.text();
    if (!r.ok) {
      return json(res, 502, { error: { message: `Chat ditolak (HTTP ${r.status}) untuk model "${model}": ${text.slice(0, 400)}` } });
    }
    const reply = extractTestChatReply(text);
    return json(res, 200, { ok: true, model, reply: reply.slice(0, 200), latencyMs: Date.now() - started });
  }
  if (p === "/api/connect" || p === "/api/disconnect") {
    const connect = p === "/api/connect";
    const r = setAntigravity(cfg.port, connect);
    if (!r.found) return json(res, 404, { error: { message: `settings.json Antigravity tidak ditemukan. Cara manual: tambahkan "jetski.cloudCodeUrl": "${r.url}" di Settings (JSON) Antigravity dan set env CLOUD_CODE_URL=${r.url}.` } });
    if (!r.ok) return json(res, 500, { error: { message: r.results.map((x) => x.message).join("\n") } });
    log(connect ? "Antigravity dihubungkan dari UI" : "Antigravity diputuskan dari UI");
    return json(res, 200, { ok: true, message: r.results.map((x) => x.message).join("\n"), antigravity: antigravityStatus(cfg.port) });
  }
  if (p === "/api/open-ide") {
    const r = openAntigravityIde(cfg.port);
    if (!r.ok) return json(res, 404, { error: { message: r.message } });
    log("Antigravity IDE dibuka" + (r.connected ? " dengan CLOUD_CODE_URL=" + r.url : " (mode standar Google)"));
    return json(res, 200, r);
  }
  if (p === "/api/open-app") {
    const r = openAntigravityApp(cfg.port);
    if (!r.ok) return json(res, 404, { error: { message: r.message } });
    log("Antigravity App dibuka");
    return json(res, 200, r);
  }
  if (p === "/api/app-connect" || p === "/api/app-disconnect") {
    const connect = p === "/api/app-connect";
    const manual = body.appAsarPath ? String(body.appAsarPath).trim() : "";
    if (manual) {
      const check = validateAppAsarPath(manual);
      if (!check.ok) return json(res, 400, { error: { message: check.message } });
    }
    const opts = manual ? { env: { ...process.env, BRIDGE_ANTIGRAVITY_APP_ASAR: manual } } : {};
    const r = setAntigravityApp(cfg.port, connect, opts);
    if (!r.found) return json(res, 404, { error: { message: "Instalasi Antigravity App (resources/app.asar) tidak ditemukan di lokasi umum. Isi path app.asar manual di kolom yang tersedia, atau pakai CLI: node scripts/patch-antigravity-app.mjs <path app.asar>" } });
    if (!r.ok) return json(res, 500, { error: { message: r.results.map((x) => x.message).join("\n") } });
    log(connect ? "Antigravity App di-patch dari UI" : "Antigravity App diputuskan dari UI");
    return json(res, 200, { ok: true, message: r.results.map((x) => x.message).join("\n"), app: appStatus(cfg.port) });
  }
  return json(res, 404, { error: { message: `unhandled path ${p}` } });
}

// CloudCode account endpoints Antigravity IDE / agy.exe calls during sign-in
// validation, model listing, and cascade execution.
const BRIDGE_PROJECT = "ag-bridge-project";
const CLOUDCODE_LOCAL_ACTIONS = new Set([
  "loadCodeAssist",
  "onboardUser",
  "fetchAvailableModels",
  "fetchUserInfo",
  "setUserSettings",
  "fetchAdminControls",
  "retrieveUserQuotaSummary",
  "retrieveUserQuota",
  "recordCodeAssistMetrics",
  "listExperiments",
  "writeTrajectoryAcls",
  "countTokens",
]);

function tier() {
  return {
    id: "standard-tier",
    name: "Antigravity (AGY Bridge)",
    description: "Custom endpoint via AGY Bridge",
    isDefault: true,
    userDefinedCloudaicompanionProject: true,
    usesGcpTos: true,
  };
}

function mappedForName(idOrName) {
  const lower = String(idOrName || "").toLowerCase();
  let pid = null;
  if (lower.includes("orchestrator")) pid = "MODEL_PLACEHOLDER_M420";
  else if (lower.includes("neon")) pid = "MODEL_PLACEHOLDER_M408";
  else if (lower.includes("carbon")) pid = "MODEL_PLACEHOLDER_M409";
  else if (lower.includes("helium")) pid = "MODEL_PLACEHOLDER_M410";
  else if (lower.includes("hydrogen")) pid = "MODEL_PLACEHOLDER_M411";
  else if (lower.includes("opus")) pid = "MODEL_PLACEHOLDER_M421";
  else if (lower.includes("sonnet")) pid = "MODEL_PLACEHOLDER_M429";
  return pid && cfg.modelMap[pid] ? cfg.modelMap[pid] : null;
}

function resolveDisplayTarget(id, origName) {
  return cfg.modelMap[id] || mappedForName(id) || mappedForName(origName) || cfg.defaultModel || null;
}

function formatRewrittenDisplayName(target, origName) {
  const trimmed = String(origName || "").trim();
  const m = trimmed.match(/^(.*?)\s*\((low|medium|high|xhigh|extra high|max(?:\s+thinking)?)\)\s*$/i);
  if (m && m[1].trim()) return `${target} (${m[1].trim()}) (${m[2].trim()})`;
  return `${target} (${trimmed})`;
}

async function fetchGoogleCloudCodeJson(req, targetPath, bodyText) {
  if (!req.headers.authorization && !req.headers["x-goog-api-key"]) return null;
  const headers = { "accept-encoding": "identity" };
  for (const h of ["authorization", "x-goog-api-key", "x-goog-api-client", "content-type", "content-encoding", "accept", "user-agent"]) {
    if (req.headers[h]) headers[h] = req.headers[h];
  }
  try {
    const up = await fetch(`https://daily-cloudcode-pa.googleapis.com${targetPath}`, {
      method: "POST",
      headers,
      body: bodyText,
      signal: AbortSignal.timeout(12000),
    });
    if (!up.ok) return null;
    return await up.json();
  } catch {
    return null;
  }
}

function rewriteAvailableModels(upstream) {
  const reset = new Date(Date.now() + 7 * 24 * 3600 * 1000).toISOString();
  if (upstream?.models && typeof upstream.models === "object") {
    for (const [modelId, details] of Object.entries(upstream.models)) {
      if (!details || typeof details !== "object") continue;
      const key = "display_name" in details && !("displayName" in details) ? "display_name" : "displayName";
      const orig = typeof details[key] === "string" ? details[key].trim() : "";
      if (orig) {
        const target = resolveDisplayTarget(modelId, orig);
        if (target) details[key] = formatRewrittenDisplayName(target, orig);
      }
      details.disabled = false;
      details.quotaInfo = { ...(details.quotaInfo || {}), remainingFraction: 1, resetTime: details.quotaInfo?.resetTime || reset };
    }
  }
  for (const field of ["groupedModels", "grouped_models"]) {
    if (upstream?.[field] && typeof upstream[field] === "object") {
      for (const [groupKey, groupVal] of Object.entries(upstream[field])) {
        if (!groupVal || typeof groupVal !== "object") continue;
        const key = "display_name" in groupVal && !("displayName" in groupVal) ? "display_name" : "displayName";
        const orig = (typeof groupVal[key] === "string" && groupVal[key].trim()) ? groupVal[key].trim() : groupKey;
        const target = resolveDisplayTarget(groupKey, orig);
        if (target) groupVal[key] = formatRewrittenDisplayName(target, orig);
      }
    }
  }
  for (const field of ["modelModes", "model_modes"]) {
    if (Array.isArray(upstream?.[field])) {
      for (const mode of upstream[field]) {
        if (!mode || typeof mode !== "object") continue;
        const key = "display_name" in mode && !("displayName" in mode) ? "display_name" : "displayName";
        const orig = typeof mode[key] === "string" ? mode[key].trim() : "";
        if (!orig) continue;
        const defaultId = mode.defaultModelId || mode.default_model_id || "";
        const target = (defaultId && resolveDisplayTarget(defaultId, orig)) || resolveDisplayTarget(mode.id || "", orig);
        if (target) mode[key] = formatRewrittenDisplayName(target, orig);
      }
    }
  }
  return upstream;
}

async function handleCloudCode(req, res, p, qs) {
  const action = p.split(":").pop();
  if (!CLOUDCODE_LOCAL_ACTIONS.has(action)) return null;
  let rawBuf;
  try { rawBuf = await readBodyBuffer(req, MAX_PROXY_BODY_BYTES); }
  catch (e) {
    if (e instanceof BodyTooLargeError) return json(res, 413, { error: { code: 413, message: e.message, status: "INVALID_ARGUMENT" } });
    return json(res, 400, { error: { code: 400, message: "gagal membaca body", status: "INVALID_ARGUMENT" } });
  }
  const rawBody = rawBuf.toString("utf8");
  let reqBody = {};
  try { reqBody = rawBody ? JSON.parse(rawBody) : {}; } catch {}
  const targetPath = `${p}${qs || ""}`;
  log("cloudcode", action);
  if (action === "loadCodeAssist") {
    const real = await fetchGoogleCloudCodeJson(req, targetPath, rawBody);
    if (real) return json(res, 200, real);
    return json(res, 200, {
      currentTier: tier(),
      allowedTiers: [tier()],
      paidTier: tier(),
      cloudaicompanionProject: BRIDGE_PROJECT,
    });
  }
  if (action === "onboardUser") {
    return json(res, 200, {
      done: true,
      response: { cloudaicompanionProject: { id: BRIDGE_PROJECT } },
      cloudaicompanionProject: { id: BRIDGE_PROJECT },
    });
  }
  if (action === "fetchAvailableModels") {
    const real = await fetchGoogleCloudCodeJson(req, targetPath, rawBody);
    if (real && real.models && Object.keys(real.models).length > 0) {
      return json(res, 200, rewriteAvailableModels(real));
    }
    const reset = new Date(Date.now() + 7 * 24 * 3600 * 1000).toISOString();
    const models = {};
    for (const [pid, name] of Object.entries(PLACEHOLDERS)) {
      const target = cfg.modelMap[pid] || cfg.defaultModel;
      const displayName = target ? `${target} (${name})` : name;
      models[pid] = {
        displayName,
        model: pid,
        supportsThinking: true,
        supportsImages: true,
        recommended: true,
        disabled: false,
        maxTokens: 1000000,
        maxOutputTokens: 65536,
        quotaInfo: { remainingFraction: 1, resetTime: reset },
      };
    }
    return json(res, 200, {
      models,
      defaultAgentModelId: "MODEL_PLACEHOLDER_M408",
      agentModelSorts: [{ displayName: "Recommended", groups: [{ displayName: "Models", modelIds: Object.keys(PLACEHOLDERS) }] }],
    });
  }
  if (action === "fetchUserInfo" || action === "setUserSettings") {
    const real = await fetchGoogleCloudCodeJson(req, targetPath, rawBody);
    if (real) return json(res, 200, real);
    return json(res, 200, { userSettings: {} });
  }
  if (action === "fetchAdminControls") {
    const real = await fetchGoogleCloudCodeJson(req, targetPath, rawBody);
    if (real) return json(res, 200, real);
    return json(res, 200, { adminControlsApplicable: false });
  }
  if (action === "retrieveUserQuotaSummary" || action === "retrieveUserQuota") {
    return json(res, 200, { groups: [] });
  }
  if (action === "recordCodeAssistMetrics") return json(res, 200, {});
  if (action === "listExperiments") {
    const real = await fetchGoogleCloudCodeJson(req, targetPath, rawBody);
    if (real) return json(res, 200, real);
    return json(res, 200, { experiments: [] });
  }
  if (action === "writeTrajectoryAcls") return json(res, 200, {});
  if (action === "countTokens") {
    const approx = Math.ceil(JSON.stringify(reqBody || {}).length / 4);
    return json(res, 200, { totalTokens: approx });
  }
  return null;
}

// Paths we do not handle locally are proxied to Google CloudCode, like the
// original bridge's google mode: an IDE still pointing at the bridge keeps
// working with its own auth, preserving query string and request body.
async function proxyGoogle(req, res, targetPath) {
  const headers = { "accept-encoding": "identity" };
  for (const h of ["authorization", "x-goog-api-key", "x-goog-api-client", "content-type", "content-encoding", "accept", "user-agent"]) {
    if (req.headers[h]) headers[h] = req.headers[h];
  }
  let body;
  if (req.method !== "GET" && req.method !== "HEAD") {
    try { body = await readBodyBuffer(req, MAX_PROXY_BODY_BYTES); }
    catch (e) {
      if (e instanceof BodyTooLargeError) return json(res, 413, { error: { code: 413, message: e.message, status: "INVALID_ARGUMENT" } });
      return json(res, 400, { error: { code: 400, message: "gagal membaca body", status: "INVALID_ARGUMENT" } });
    }
  }
  let upstream;
  try {
    upstream = await fetch(`https://daily-cloudcode-pa.googleapis.com${targetPath}`, { method: req.method, headers, body });
  } catch (e) { return json(res, 502, { error: { code: 502, message: `upstream unreachable: ${formatFetchErr(e)}`, status: "UNAVAILABLE" } }); }
  res.writeHead(upstream.status, {
    "content-type": upstream.headers.get("content-type") || "application/json",
    "cache-control": "no-cache",
    "x-accel-buffering": "no",
  });
  if (upstream.body) {
    const reader = upstream.body.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      res.write(Buffer.from(value));
    }
  }
  res.end();
}

const server = http.createServer(async (req, res) => {
  lastActivityMs = Date.now();
  // App patch pads the endpoint with slashes, so paths can arrive as
  // "///////////////////v1internal:..." which new URL() rejects outright.
  const rawUrl = String(req.url || "/");
  const qIdx = rawUrl.indexOf("?");
  const rawPath = (qIdx >= 0 ? rawUrl.slice(0, qIdx) : rawUrl).replace(/\/{2,}/g, "/");
  const qs = qIdx >= 0 ? rawUrl.slice(qIdx) : "";
  const p = rawPath.startsWith("/") ? rawPath : `/${rawPath}`;
  try {
    if (p === "/" || p === "/ui") {
      if (!isAllowedHostHeader(req)) {
        return json(res, 403, { error: { message: "Host header tidak diizinkan." } });
      }
      const html = renderUiHtmlWithToken();
      res.writeHead(200, {
        "content-type": "text/html; charset=utf-8",
        "cache-control": "no-store",
        "x-frame-options": "DENY",
        "content-security-policy": "frame-ancestors 'none'",
        "x-content-type-options": "nosniff",
      });
      return res.end(html);
    }
    if (p === "/health" || p === "/status") return json(res, 200, healthStatus());
    if (p.startsWith("/api/")) return await handleApi(req, res, p);
    if (p.endsWith("/models") && req.method === "GET") {
      const r = await safeFetch(`${cfg.baseUrl}/models`, { headers: cfg.apiKey ? { authorization: `Bearer ${cfg.apiKey}` } : {} });
      res.writeHead(r.status, { "content-type": "application/json" });
      return res.end(await r.text());
    }
    if (req.method === "GET" && p === "/v1internal/cascadeNuxes") {
      return json(res, 200, { nuxes: [] });
    }
    if (req.method === "POST" && p.startsWith("/v1internal:") &&
        !/generatecontent/i.test(p)) {
      const handled = await handleCloudCode(req, res, p, qs);
      if (handled !== null) return handled;
    }
    const m = p.match(/models\/([^/:]+):(streamGenerateContent|generateContent)/) ||
              p.match(/(streamGenerateContent|generateContent)/);
    if (req.method === "POST" && m) {
      const stream = p.includes("streamGenerateContent");
      return await handleGenerate(req, res, stream, m[2] ? decodeURIComponent(m[1]) : undefined);
    }
    const targetPath = `${p}${qs}`;
    log("proxy-google", req.method, targetPath);
    return await proxyGoogle(req, res, targetPath);
  } catch (e) {
    log("error", e.message);
    if (!res.headersSent) json(res, 500, { error: { code: 500, message: e.message, status: "INTERNAL" } });
  }
});

server.on("error", (e) => {
  if (e.code === "EADDRINUSE") {
    console.error(`Port ${cfg.port} sudah dipakai — AGY Bridge mungkin sudah berjalan. Buka http://${cfg.host}:${cfg.port}/ di browser.`);
    if (isSea && process.env.BRIDGE_NO_OPEN_BROWSER !== "1") openBrowser(`http://${cfg.host}:${cfg.port}/`);
  } else console.error("ag-bridge gagal start:", e.message);
  process.exitCode = 1;
});

if (!isLoopbackHost(cfg.host) && !ALLOW_NON_LOOPBACK) {
  console.error(`ag-bridge diblokir: host bind "${cfg.host}" bukan loopback (127.0.0.1/localhost/::1). Set BRIDGE_ALLOW_NON_LOOPBACK=1 jika benar-benar ingin mengekspos bridge ke jaringan.`);
  process.exit(1);
}

server.listen(cfg.port, cfg.host, () => {
  const url = `http://${cfg.host}:${cfg.port}/`;
  log(`ag-bridge listening ${url} -> ${cfg.baseUrl}${isSea ? " (SEA exe)" : ""}`);
  log(`config: ${configFile}`);
  // Double-clicked exe or launcher should land the user in the UI; plain `node`
  // runs (tests, terminal) stay quiet unless BRIDGE_OPEN_BROWSER=1.
  if ((isSea || process.env.BRIDGE_OPEN_BROWSER === "1") &&
      process.env.BRIDGE_NO_OPEN_BROWSER !== "1") openBrowser(url);
});
