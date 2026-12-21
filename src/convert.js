// Gemini / CloudCode <-> OpenAI chat/completions conversion.

export function partsToOpenAIContent(parts = []) {
  const out = [];
  for (const p of parts) {
    if (!p || p.thought === true) continue;
    if (typeof p.text === "string") {
      if (p.text.length > 0) out.push({ type: "text", text: p.text });
    } else if (p.inlineData?.data) {
      const mime = p.inlineData.mimeType || "image/png";
      out.push({ type: "image_url", image_url: { url: `data:${mime};base64,${p.inlineData.data}` } });
    } else if (p.fileData?.fileUri) {
      out.push({ type: "image_url", image_url: { url: p.fileData.fileUri } });
    }
  }
  if (out.length === 0) return null;
  if (out.length === 1 && out[0].type === "text") return out[0].text;
  return out;
}

const SCHEMA_TYPES = new Set(["object", "array", "string", "number", "integer", "boolean", "null"]);
const DROP_SCHEMA_KEYS = new Set(["propertyOrdering", "example", "nullable"]);

export function normalizeSchema(schema) {
  if (!schema || typeof schema !== "object") return schema;
  if (Array.isArray(schema)) return schema.map(normalizeSchema);
  const out = {};
  for (const [k, v] of Object.entries(schema)) {
    if (DROP_SCHEMA_KEYS.has(k) || v === undefined) continue;
    if (k === "type" && typeof v === "string") {
      const lower = v.toLowerCase();
      out.type = SCHEMA_TYPES.has(lower) ? lower : "string";
    } else if (k === "properties" && v && typeof v === "object" && !Array.isArray(v)) {
      const props = {};
      for (const [pk, pv] of Object.entries(v)) props[pk] = normalizeSchema(pv);
      out.properties = props;
    } else if (k === "items" && v && typeof v === "object") {
      out.items = normalizeSchema(v);
    } else if ((k === "anyOf" || k === "oneOf" || k === "allOf") && Array.isArray(v)) {
      out[k] = v.map(normalizeSchema);
    } else if (k === "additionalProperties" && v && typeof v === "object") {
      out.additionalProperties = normalizeSchema(v);
    } else if (k === "format" && v === "enum") {
      // Gemini sets format: "enum" alongside enum array; OpenAI JSON Schema rejects unknown format.
      continue;
    } else {
      out[k] = v;
    }
  }
  if (out.type === "object" && !out.properties) out.properties = {};
  return out;
}

function serializeToolResponse(resp) {
  if (typeof resp === "string") return resp;
  if (resp && typeof resp === "object" && !Array.isArray(resp)) {
    const keys = Object.keys(resp);
    if (keys.length === 1 && typeof resp[keys[0]] === "string" && (keys[0] === "output" || keys[0] === "result" || keys[0] === "content")) {
      return resp[keys[0]];
    }
  }
  return JSON.stringify(resp ?? {});
}

export function geminiToOpenAI(body, model) {
  const req = body?.request ?? body ?? {};
  const messages = [];
  const sysParts = req.systemInstruction?.parts;
  if (sysParts?.length) {
    const text = sysParts.map((p) => (p?.thought ? "" : (p?.text ?? ""))).filter(Boolean).join("\n").trim();
    if (text) messages.push({ role: "system", content: text });
  }
  const pendingCalls = new Map();
  let callSeq = 0;
  for (const c of req.contents ?? []) {
    const role = c.role === "model" ? "assistant" : "user";
    const parts = c.parts ?? [];
    const toolCalls = [];
    const toolResults = [];
    const normal = [];
    for (const p of parts) {
      if (!p || p.thought === true) continue;
      if (p.functionCall) {
        const name = p.functionCall.name;
        const id = p.functionCall.id || `call_${callSeq++}_${name}`;
        if (!pendingCalls.has(name)) pendingCalls.set(name, []);
        pendingCalls.get(name).push(id);
        toolCalls.push({
          id,
          type: "function",
          function: { name, arguments: JSON.stringify(p.functionCall.args ?? {}) },
        });
      } else if (p.functionResponse) {
        const name = p.functionResponse.name;
        const q = pendingCalls.get(name);
        const fallbackId = q?.length ? q.shift() : `call_0_${name}`;
        toolResults.push({
          role: "tool",
          tool_call_id: p.functionResponse.id || fallbackId,
          content: serializeToolResponse(p.functionResponse.response),
        });
      } else {
        normal.push(p);
      }
    }
    if (toolResults.length) messages.push(...toolResults);
    if (normal.length || toolCalls.length) {
      const content = normal.length ? partsToOpenAIContent(normal) : null;
      const hasContent = content !== null && content !== "" && (!Array.isArray(content) || content.length > 0);
      if (hasContent || toolCalls.length) {
        const msg = { role, content: hasContent ? content : null };
        if (toolCalls.length) msg.tool_calls = toolCalls;
        messages.push(msg);
      }
    }
  }
  const gc = req.generationConfig ?? {};
  const out = { model, messages, stream: true, stream_options: { include_usage: true } };
  if (gc.temperature !== undefined) out.temperature = gc.temperature;
  if (gc.topP !== undefined) out.top_p = gc.topP;
  if (gc.maxOutputTokens !== undefined) out.max_tokens = gc.maxOutputTokens;
  if (gc.stopSequences?.length) out.stop = gc.stopSequences;
  const decls = (req.tools ?? []).flatMap((t) => t.functionDeclarations ?? []);
  if (decls.length) {
    out.tools = decls.map((d) => ({
      type: "function",
      function: {
        name: d.name,
        description: d.description ?? "",
        parameters: normalizeSchema(d.parameters ?? d.parametersJsonSchema) ?? { type: "object", properties: {} },
      },
    }));
  }
  return out;
}

const FINISH = {
  stop: "STOP",
  length: "MAX_TOKENS",
  tool_calls: "STOP",
  function_call: "STOP",
  content_filter: "SAFETY",
};

function parseToolArgs(rawArgs) {
  if (rawArgs && typeof rawArgs === "object") return rawArgs;
  const str = typeof rawArgs === "string" ? rawArgs.trim() : "";
  if (!str) return {};
  try {
    const parsed = JSON.parse(str);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : { _value: parsed };
  } catch {
    return { _raw: rawArgs };
  }
}

export function openAIChunkToGemini(chunk, model) {
  const choice = chunk.choices?.[0];
  const parts = [];
  const delta = choice?.delta ?? {};
  const reasoning = delta.reasoning_content || delta.reasoning || delta.reasoning_text;
  if (reasoning) parts.push({ text: reasoning, thought: true });
  if (delta.content) parts.push({ text: delta.content });
  (delta.tool_calls ?? []).forEach((tc, idx) => {
    if (tc.function?.name) {
      parts.push({
        functionCall: {
          id: tc.id || `call_${idx}_${tc.function.name}`,
          name: tc.function.name,
          args: parseToolArgs(tc.function.arguments),
        },
      });
    }
  });
  const candidate = { content: { role: "model", parts }, index: 0 };
  if (choice?.finish_reason) candidate.finishReason = FINISH[choice.finish_reason] ?? "STOP";
  const res = { candidates: [candidate], modelVersion: model, responseId: chunk.id };
  if (chunk.usage) {
    res.usageMetadata = {
      promptTokenCount: chunk.usage.prompt_tokens ?? 0,
      candidatesTokenCount: chunk.usage.completion_tokens ?? 0,
      totalTokenCount: chunk.usage.total_tokens ?? 0,
    };
  }
  return res;
}

export function openAIToGemini(resp, model) {
  const choice = resp.choices?.[0] ?? {};
  const msg = choice.message ?? {};
  const parts = [];
  const reasoning = msg.reasoning_content || msg.reasoning || msg.reasoning_text;
  if (reasoning) parts.push({ text: reasoning, thought: true });
  if (msg.content) parts.push({ text: msg.content });
  (msg.tool_calls ?? []).forEach((tc, idx) => {
    if (tc.function?.name) {
      parts.push({
        functionCall: {
          id: tc.id || `call_${idx}_${tc.function.name}`,
          name: tc.function.name,
          args: parseToolArgs(tc.function.arguments),
        },
      });
    }
  });
  return {
    candidates: [{ content: { role: "model", parts }, finishReason: FINISH[choice.finish_reason] ?? "STOP", index: 0 }],
    modelVersion: model,
    responseId: resp.id,
    usageMetadata: resp.usage ? {
      promptTokenCount: resp.usage.prompt_tokens ?? 0,
      candidatesTokenCount: resp.usage.completion_tokens ?? 0,
      totalTokenCount: resp.usage.total_tokens ?? 0,
    } : undefined,
  };
}
