// Mock OpenAI endpoint + bridge integration test. No real keys.
import http from "node:http";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

let lastPayload = null;
let retryCount = 0;

const mock = http.createServer(async (req, res) => {
  let raw = ""; for await (const c of req) raw += c;
  lastPayload = JSON.parse(raw || "{}");
  const msgStr = JSON.stringify(lastPayload.messages || []);

  // Simulate strict provider rejecting max_tokens > 8192 and stream_options
  if (req.url === "/v1/chat/completions" && msgStr.includes("retry_400_test")) {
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

  // Simulate missing delta on finish_reason + choices:[] usage chunk + delta.reasoning
  if (req.url === "/v1/chat/completions" && msgStr.includes("empty_delta_test")) {
    res.writeHead(200, { "content-type": "text/event-stream" });
    const send = (o) => res.write(`data: ${JSON.stringify(o)}\n\n`);
    send({ id: "c2", choices: [{ delta: { reasoning: "pikir", tool_calls: [{ index: 0, id: "call_x", function: { name: "ping", arguments: "{\"n\":1}" } }] }, finish_reason: null }] });
    send({ id: "c2", choices: [{ finish_reason: "tool_calls" }] }); // missing delta!
    send({ id: "c2", choices: [], usage: { prompt_tokens: 5, completion_tokens: 2, total_tokens: 7 } });
    res.write("data: [DONE]\n\n");
    return res.end();
  }

  // Simulate tool_calls flushed only at [DONE] (no finish_reason chunk)
  if (req.url === "/v1/chat/completions" && msgStr.includes("done_flush_test")) {
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.write(`data: ${JSON.stringify({ id: "c3", choices: [{ delta: { tool_calls: [{ index: 0, id: "call_done", function: { name: "echo", arguments: "{\"v\":42}" } }] }, finish_reason: null }] })}\n\n`);
    res.write("data: [DONE]\n\n");
    return res.end();
  }

  // Simulate upstream ignoring stream=true and returning application/json
  if (req.url === "/v1/chat/completions" && msgStr.includes("json_fallback_test")) {
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ id: "chatcmpl-json", choices: [{ message: { role: "assistant", content: "json ok" }, finish_reason: "stop" }] }));
  }

  if (!lastPayload.stream) {
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ id: "chatcmpl-1", choices: [{ message: { role: "assistant", content: "halo dari mock" }, finish_reason: "stop" }], usage: { prompt_tokens: 10, completion_tokens: 4, total_tokens: 14 } }));
  }
  res.writeHead(200, { "content-type": "text/event-stream" });
  const send = (o) => res.write(`data: ${JSON.stringify(o)}\n\n`);
  send({ id: "c1", choices: [{ delta: { reasoning_content: "mikir", content: "Ha" }, finish_reason: null }] });
  send({ id: "c1", choices: [{ delta: { content: "lo" }, finish_reason: null }] });
  send({ id: "c1", choices: [{ delta: { tool_calls: [{ index: 0, id: "call_1", function: { name: "read_file", arguments: "{\"path\":" } }] }, finish_reason: null }] });
  send({ id: "c1", choices: [{ delta: { tool_calls: [{ index: 0, function: { arguments: "\"a.txt\"}" } }] }, finish_reason: null }] });
  send({ id: "c1", choices: [{ delta: {}, finish_reason: "tool_calls" }], usage: { prompt_tokens: 20, completion_tokens: 8, total_tokens: 28 } });
  res.write("data: [DONE]\n\n"); res.end();
});
await new Promise((r) => mock.listen(18099, "127.0.0.1", r));

const bridge = spawn(process.execPath, ["src/server.js"], {
  cwd: fileURLToPath(new URL("..", import.meta.url)),
  env: {
    ...process.env,
    BRIDGE_PORT: "15099",
    BRIDGE_BASE_URL: "http://127.0.0.1:18099/v1",
    BRIDGE_API_KEY: "test-key",
    BRIDGE_MODEL: "mock-model",
    BRIDGE_ADMIN_TOKEN: "mock-test-admin-token",
    BRIDGE_SKIP_ENV_SYNC: "1",
    BRIDGE_NO_OPEN_BROWSER: "1",
  },
  stdio: "inherit",
});
await new Promise((r) => setTimeout(r, 800));

const geminiReq = {
  request: {
    contents: [
      { role: "user", parts: [{ text: "baca a.txt" }, { inlineData: { mimeType: "image/png", data: "iVBORw0KGgo=" } }] },
      { role: "model", parts: [{ functionCall: { id: "call_0", name: "list_dir", args: {} } }] },
      { role: "user", parts: [{ functionResponse: { id: "call_0", name: "list_dir", response: { files: ["a.txt"] } } }] },
    ],
    systemInstruction: { parts: [{ text: "Kamu asisten." }] },
    generationConfig: { temperature: 0.2, topK: 40, maxOutputTokens: 512 },
    tools: [{ functionDeclarations: [{ name: "read_file", description: "read", parameters: { type: "object", properties: { path: { type: "string" } } } }] }],
  },
  model: "MODEL_PLACEHOLDER_M408",
};

let fail = 0;
const check = (name, cond) => { console.log(cond ? "PASS" : "FAIL", name); if (!cond) fail++; };

// streaming
const r1 = await fetch("http://127.0.0.1:15099/v1internal:streamGenerateContent?alt=sse", {
  method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(geminiReq),
});
const text1 = await r1.text();
check("stream status 200", r1.status === 200);
check("upstream got system+tools+image", lastPayload.messages[0].role === "system" && lastPayload.tools?.[0].function.name === "read_file" && JSON.stringify(lastPayload.messages).includes("image_url"));
check("non-standard top_k omitted", !("top_k" in lastPayload));
check("upstream model mapped to default", lastPayload.model === "mock-model");
check("tool result converted", lastPayload.messages.some((m) => m.role === "tool"));
check("stream text parts", text1.includes('"Ha"') && text1.includes('"lo"'));
check("stream thought part", text1.includes('"thought":true'));
check("stream functionCall assembled", text1.includes('"functionCall"') && text1.includes("a.txt"));
check("stream usageMetadata", text1.includes('"promptTokenCount":20'));
check("cloudcode wrapper", text1.includes('"response"'));

// non-streaming
const r2 = await fetch("http://127.0.0.1:15099/v1beta/models/gemini-x:generateContent", {
  method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ contents: [{ role: "user", parts: [{ text: "hai" }] }] }),
});
const j2 = await r2.json();
check("non-stream text", j2.candidates?.[0]?.content?.parts?.[0]?.text === "halo dari mock");
check("non-stream finishReason", j2.candidates?.[0]?.finishReason === "STOP");
check("non-stream usage", j2.usageMetadata?.totalTokenCount === 14);

const r3 = await fetch("http://127.0.0.1:15099/health");
const h3 = await r3.json();
check("health slim without sensitive fields", h3.ok === true && h3.status === "ok" && !("baseUrl" in h3) && !("recentRequests" in h3));

const r3s = await fetch("http://127.0.0.1:15099/api/status", { headers: { "x-bridge-token": "mock-test-admin-token" } });
const s3 = await r3s.json();
check("authenticated /api/status has recentRequests", r3s.status === 200 && Array.isArray(s3.recentRequests) && s3.recentRequests.length >= 2);

// Regression: thought parts skipped, uppercase schema normalized, FIFO tool_call_id matching,
// role=model functionResponse, missing delta on finish, choices:[] usage
const r4 = await fetch("http://127.0.0.1:15099/v1internal:streamGenerateContent?alt=sse", {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify({
    model: "models/MODEL_PLACEHOLDER_M408",
    request: {
      contents: [
        { role: "model", parts: [{ thought: true, text: "rahasia" }, { thoughtSignature: "sig" }, { functionCall: { name: "a", args: {} } }, { functionCall: { name: "b", args: {} } }] },
        { role: "model", parts: [{ functionResponse: { name: "a", response: { output: "ok-a" } } }, { functionResponse: { name: "b", response: "ok-b" } }] },
        { role: "user", parts: [{ text: "empty_delta_test" }] },
      ],
      tools: [{ functionDeclarations: [{ name: "ping", parameters: { type: "OBJECT", propertyOrdering: ["n"], properties: { n: { type: "INTEGER", nullable: true } } } }] }],
    },
  }),
});
const text4 = await r4.text();
check("empty delta on finish does not crash & flushes tool", r4.status === 200 && text4.includes('"ping"') && text4.includes('"thought":true'));
check("thought history not leaked into assistant content", !lastPayload.messages.some((m) => m.role === "assistant" && m.content && JSON.stringify(m.content).includes("rahasia")));
check("schema types lowercased & Gemini keys stripped",
  lastPayload.tools?.[0]?.function?.parameters?.type === "object" &&
  lastPayload.tools?.[0]?.function?.parameters?.properties?.n?.type === "integer" &&
  !("propertyOrdering" in lastPayload.tools[0].function.parameters) &&
  !("nullable" in lastPayload.tools[0].function.parameters.properties.n));
const toolCalls = lastPayload.messages.find((m) => m.tool_calls)?.tool_calls || [];
const toolRes = lastPayload.messages.filter((m) => m.role === "tool");
check("FIFO tool_call_id matched & output unwrapped",
  toolCalls.length === 2 && toolRes.length === 2 &&
  toolRes[0].tool_call_id === toolCalls[0].id && toolRes[0].content === "ok-a" &&
  toolRes[1].tool_call_id === toolCalls[1].id && toolRes[1].content === "ok-b");

// Regression: stream=true but upstream returns application/json
const r5 = await fetch("http://127.0.0.1:15099/v1internal:streamGenerateContent?alt=sse", {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ request: { contents: [{ role: "user", parts: [{ text: "json_fallback_test" }] }] } }),
});
const text5 = await r5.text();
check("stream fallback when upstream returns json", r5.status === 200 && text5.includes("json ok"));

// Regression: tool_calls flushed on [DONE] when finish_reason absent
const r6 = await fetch("http://127.0.0.1:15099/v1internal:streamGenerateContent?alt=sse", {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ request: { contents: [{ role: "user", parts: [{ text: "done_flush_test" }] }] } }),
});
const text6 = await r6.text();
check("tool_calls flushed on [DONE]", r6.status === 200 && text6.includes('"echo"') && text6.includes("42"));

// Regression: auto-retry when upstream rejects high max_tokens (65536)
const r7 = await fetch("http://127.0.0.1:15099/v1internal:streamGenerateContent?alt=sse", {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ request: { generationConfig: { maxOutputTokens: 65536 }, contents: [{ role: "user", parts: [{ text: "retry_400_test" }] }] } }),
});
const text7 = await r7.text();
check("auto-retry without max_tokens on HTTP 400", r7.status === 200 && text7.includes("retry-ok") && retryCount === 2);

// Regression: CloudCode writeTrajectoryAcls & countTokens handled locally
const r8 = await fetch("http://127.0.0.1:15099/v1internal:writeTrajectoryAcls", {
  method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ project: "ag-bridge-project" }),
});
check("writeTrajectoryAcls returns 200", r8.status === 200);
const r9 = await fetch("http://127.0.0.1:15099/v1internal:countTokens", {
  method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ contents: [{ parts: [{ text: "hello world" }] }] }),
});
const j9 = await r9.json();
check("countTokens returns totalTokens", r9.status === 200 && typeof j9.totalTokens === "number" && j9.totalTokens > 0);

bridge.kill(); mock.close();
console.log(fail ? `${fail} FAILURES` : "ALL TESTS PASSED");
process.exit(fail ? 1 : 0);
