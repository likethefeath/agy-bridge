// Gemini / CloudCode <-> OpenAI chat/completions conversion.
// 1:1 behavioral parity with src/convert.js.

use std::collections::{HashMap, VecDeque};
use serde_json::{json, Map, Value};

const SCHEMA_TYPES: &[&str] = &[
    "object", "array", "string", "number", "integer", "boolean", "null",
];
const DROP_SCHEMA_KEYS: &[&str] = &["propertyOrdering", "example", "nullable"];

pub fn parts_to_openai_content(parts: &[Value]) -> Option<Value> {
    let mut out: Vec<Value> = Vec::new();
    for p in parts {
        let Some(obj) = p.as_object() else { continue };
        if obj.get("thought").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if let Some(text) = obj.get("text").and_then(Value::as_str) {
            if !text.is_empty() {
                out.push(json!({ "type": "text", "text": text }));
            }
        } else if let Some(data) = obj
            .get("inlineData")
            .and_then(|d| d.get("data"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let mime = obj
                .get("inlineData")
                .and_then(|d| d.get("mimeType"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("image/png");
            out.push(json!({
                "type": "image_url",
                "image_url": { "url": format!("data:{mime};base64,{data}") }
            }));
        } else if let Some(uri) = obj
            .get("fileData")
            .and_then(|d| d.get("fileUri"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            out.push(json!({
                "type": "image_url",
                "image_url": { "url": uri }
            }));
        }
    }
    if out.is_empty() {
        return None;
    }
    if out.len() == 1 && out[0].get("type").and_then(Value::as_str) == Some("text") {
        return out[0].get("text").cloned();
    }
    Some(Value::Array(out))
}

pub fn normalize_schema(schema: &Value) -> Value {
    match schema {
        Value::Array(arr) => Value::Array(arr.iter().map(normalize_schema).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if DROP_SCHEMA_KEYS.contains(&k.as_str()) || v.is_null() {
                    continue;
                }
                if k == "type" {
                    if let Some(s) = v.as_str() {
                        let lower = s.to_ascii_lowercase();
                        let mapped = if SCHEMA_TYPES.contains(&lower.as_str()) {
                            lower
                        } else {
                            "string".to_string()
                        };
                        out.insert(k.clone(), Value::String(mapped));
                        continue;
                    }
                } else if k == "properties" {
                    if let Some(pmap) = v.as_object() {
                        let mut props = Map::new();
                        for (pk, pv) in pmap {
                            props.insert(pk.clone(), normalize_schema(pv));
                        }
                        out.insert(k.clone(), Value::Object(props));
                        continue;
                    }
                } else if k == "items" && v.is_object() {
                    out.insert(k.clone(), normalize_schema(v));
                    continue;
                } else if (k == "anyOf" || k == "oneOf" || k == "allOf") && v.is_array() {
                    out.insert(k.clone(), normalize_schema(v));
                    continue;
                } else if k == "additionalProperties" && v.is_object() {
                    out.insert(k.clone(), normalize_schema(v));
                    continue;
                } else if k == "format" && v.as_str() == Some("enum") {
                    continue;
                }
                out.insert(k.clone(), v.clone());
            }
            if out.get("type").and_then(Value::as_str) == Some("object")
                && !out.contains_key("properties")
            {
                out.insert("properties".to_string(), Value::Object(Map::new()));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn serialize_tool_response(resp: Option<&Value>) -> String {
    let Some(v) = resp else {
        return "{}".to_string();
    };
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    if let Some(obj) = v.as_object() {
        if obj.len() == 1 {
            if let Some((k, val)) = obj.iter().next() {
                if matches!(k.as_str(), "output" | "result" | "content") {
                    if let Some(s) = val.as_str() {
                        return s.to_string();
                    }
                }
            }
        }
    }
    serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string())
}

pub fn gemini_to_openai(body: &Value, model: &str) -> Value {
    let req = body.get("request").unwrap_or(body);
    let mut messages: Vec<Value> = Vec::new();

    if let Some(sys_parts) = req
        .get("systemInstruction")
        .and_then(|s| s.get("parts"))
        .and_then(Value::as_array)
    {
        let text = sys_parts
            .iter()
            .filter_map(|p| {
                if p.get("thought").and_then(Value::as_bool) == Some(true) {
                    return None;
                }
                p.get("text").and_then(Value::as_str).filter(|s| !s.is_empty())
            })
            .collect::<Vec<_>>()
            .join("\n");
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            messages.push(json!({ "role": "system", "content": trimmed }));
        }
    }

    let mut pending_calls: HashMap<String, VecDeque<String>> = HashMap::new();
    let mut call_seq: usize = 0;

    if let Some(contents) = req.get("contents").and_then(Value::as_array) {
        for c in contents {
            let role = if c.get("role").and_then(Value::as_str) == Some("model") {
                "assistant"
            } else {
                "user"
            };
            let parts = c
                .get("parts")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);

            let mut tool_calls: Vec<Value> = Vec::new();
            let mut tool_results: Vec<Value> = Vec::new();
            let mut normal: Vec<Value> = Vec::new();

            for p in parts {
                if p.get("thought").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                if let Some(fc) = p.get("functionCall").and_then(Value::as_object) {
                    let name = fc
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                        .to_string();
                    let id = fc
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            let id = format!("call_{call_seq}_{name}");
                            call_seq += 1;
                            id
                        });
                    pending_calls.entry(name.clone()).or_default().push_back(id.clone());
                    let args_str = serde_json::to_string(fc.get("args").unwrap_or(&json!({})))
                        .unwrap_or_else(|_| "{}".to_string());
                    tool_calls.push(json!({
                        "id": id,
                        "type": "function",
                        "function": { "name": name, "arguments": args_str }
                    }));
                } else if let Some(fr) = p.get("functionResponse").and_then(Value::as_object) {
                    let name = fr
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                        .to_string();
                    let fallback_id = pending_calls
                        .get_mut(&name)
                        .and_then(VecDeque::pop_front)
                        .unwrap_or_else(|| format!("call_0_{name}"));
                    let tool_call_id = fr
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or(fallback_id);
                    tool_results.push(json!({
                        "role": "tool",
                        "tool_call_id": tool_call_id,
                        "content": serialize_tool_response(fr.get("response"))
                    }));
                } else {
                    normal.push(p.clone());
                }
            }

            if !tool_results.is_empty() {
                messages.extend(tool_results);
            }
            if !normal.is_empty() || !tool_calls.is_empty() {
                let content = if normal.is_empty() {
                    None
                } else {
                    parts_to_openai_content(&normal)
                };
                let has_content = match &content {
                    None | Some(Value::Null) => false,
                    Some(Value::String(s)) => !s.is_empty(),
                    Some(Value::Array(a)) => !a.is_empty(),
                    _ => true,
                };
                if has_content || !tool_calls.is_empty() {
                    let mut msg = Map::new();
                    msg.insert("role".into(), Value::String(role.into()));
                    msg.insert(
                        "content".into(),
                        if has_content {
                            content.unwrap_or(Value::Null)
                        } else {
                            Value::Null
                        },
                    );
                    if !tool_calls.is_empty() {
                        msg.insert("tool_calls".into(), Value::Array(tool_calls));
                    }
                    messages.push(Value::Object(msg));
                }
            }
        }
    }

    let mut out = Map::new();
    out.insert("model".into(), Value::String(model.to_string()));
    out.insert("messages".into(), Value::Array(messages));
    out.insert("stream".into(), Value::Bool(true));
    out.insert("stream_options".into(), json!({ "include_usage": true }));

    if let Some(gc) = req.get("generationConfig").and_then(Value::as_object) {
        if let Some(t) = gc.get("temperature") {
            out.insert("temperature".into(), t.clone());
        }
        if let Some(tp) = gc.get("topP") {
            out.insert("top_p".into(), tp.clone());
        }
        if let Some(mt) = gc.get("maxOutputTokens") {
            out.insert("max_tokens".into(), mt.clone());
        }
        if let Some(stops) = gc.get("stopSequences").and_then(Value::as_array) {
            if !stops.is_empty() {
                out.insert("stop".into(), Value::Array(stops.clone()));
            }
        }
    }

    let mut tools_out: Vec<Value> = Vec::new();
    if let Some(tools) = req.get("tools").and_then(Value::as_array) {
        for t in tools {
            if let Some(decls) = t.get("functionDeclarations").and_then(Value::as_array) {
                for d in decls {
                    let name = d.get("name").and_then(Value::as_str).unwrap_or("");
                    if name.is_empty() {
                        continue;
                    }
                    let desc = d.get("description").and_then(Value::as_str).unwrap_or("");
                    let raw_params = d.get("parameters").or_else(|| d.get("parametersJsonSchema"));
                    let params = match raw_params {
                        Some(p) if !p.is_null() => normalize_schema(p),
                        _ => json!({ "type": "object", "properties": {} }),
                    };
                    tools_out.push(json!({
                        "type": "function",
                        "function": {
                            "name": name,
                            "description": desc,
                            "parameters": params
                        }
                    }));
                }
            }
        }
    }
    if !tools_out.is_empty() {
        out.insert("tools".into(), Value::Array(tools_out));
    }

    Value::Object(out)
}

fn map_finish_reason(reason: &str) -> &'static str {
    match reason {
        "stop" => "STOP",
        "length" => "MAX_TOKENS",
        "tool_calls" | "function_call" => "STOP",
        "content_filter" => "SAFETY",
        _ => "STOP",
    }
}

fn parse_tool_args(raw: Option<&Value>) -> Value {
    match raw {
        Some(Value::Object(m)) => Value::Object(m.clone()),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return json!({});
            }
            match serde_json::from_str::<Value>(trimmed) {
                Ok(Value::Object(m)) => Value::Object(m),
                Ok(other) => json!({ "_value": other }),
                Err(_) => json!({ "_raw": s }),
            }
        }
        _ => json!({}),
    }
}

fn extract_reasoning(obj: &Map<String, Value>) -> Option<&str> {
    obj.get("reasoning_content")
        .or_else(|| obj.get("reasoning"))
        .or_else(|| obj.get("reasoning_text"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn usage_to_gemini(usage: &Value) -> Value {
    json!({
        "promptTokenCount": usage.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0),
        "candidatesTokenCount": usage.get("completion_tokens").and_then(Value::as_u64).unwrap_or(0),
        "totalTokenCount": usage.get("total_tokens").and_then(Value::as_u64).unwrap_or(0),
    })
}

pub fn openai_chunk_to_gemini(chunk: &Value, model: &str) -> Value {
    let choice = chunk
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|a| a.first());
    let delta = choice.and_then(|c| c.get("delta")).and_then(Value::as_object);

    let mut parts: Vec<Value> = Vec::new();
    if let Some(d) = delta {
        if let Some(r) = extract_reasoning(d) {
            parts.push(json!({ "text": r, "thought": true }));
        }
        if let Some(c) = d.get("content").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            parts.push(json!({ "text": c }));
        }
        if let Some(tcs) = d.get("tool_calls").and_then(Value::as_array) {
            for (idx, tc) in tcs.iter().enumerate() {
                if let Some(name) = tc
                    .get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    let id = tc
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("call_{idx}_{name}"));
                    let args = parse_tool_args(tc.get("function").and_then(|f| f.get("arguments")));
                    parts.push(json!({
                        "functionCall": { "id": id, "name": name, "args": args }
                    }));
                }
            }
        }
    }

    let mut candidate = Map::new();
    candidate.insert(
        "content".into(),
        json!({ "role": "model", "parts": parts }),
    );
    candidate.insert("index".into(), json!(0));
    if let Some(fr) = choice
        .and_then(|c| c.get("finish_reason"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        candidate.insert("finishReason".into(), Value::String(map_finish_reason(fr).into()));
    }

    let mut res = Map::new();
    res.insert("candidates".into(), Value::Array(vec![Value::Object(candidate)]));
    res.insert("modelVersion".into(), Value::String(model.to_string()));
    if let Some(id) = chunk.get("id") {
        if !id.is_null() {
            res.insert("responseId".into(), id.clone());
        }
    }
    if let Some(usage) = chunk.get("usage").filter(|u| u.is_object()) {
        res.insert("usageMetadata".into(), usage_to_gemini(usage));
    }
    Value::Object(res)
}

pub fn openai_to_gemini(resp: &Value, model: &str) -> Value {
    let choice = resp
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|a| a.first());
    let msg = choice.and_then(|c| c.get("message")).and_then(Value::as_object);

    let mut parts: Vec<Value> = Vec::new();
    if let Some(m) = msg {
        if let Some(r) = extract_reasoning(m) {
            parts.push(json!({ "text": r, "thought": true }));
        }
        if let Some(c) = m.get("content").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            parts.push(json!({ "text": c }));
        }
        if let Some(tcs) = m.get("tool_calls").and_then(Value::as_array) {
            for (idx, tc) in tcs.iter().enumerate() {
                if let Some(name) = tc
                    .get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    let id = tc
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("call_{idx}_{name}"));
                    let args = parse_tool_args(tc.get("function").and_then(|f| f.get("arguments")));
                    parts.push(json!({
                        "functionCall": { "id": id, "name": name, "args": args }
                    }));
                }
            }
        }
    }

    let finish = choice
        .and_then(|c| c.get("finish_reason"))
        .and_then(Value::as_str)
        .map(map_finish_reason)
        .unwrap_or("STOP");

    let mut res = Map::new();
    res.insert(
        "candidates".into(),
        json!([{
            "content": { "role": "model", "parts": parts },
            "finishReason": finish,
            "index": 0
        }]),
    );
    res.insert("modelVersion".into(), Value::String(model.to_string()));
    if let Some(id) = resp.get("id").filter(|v| !v.is_null()) {
        res.insert("responseId".into(), id.clone());
    }
    if let Some(usage) = resp.get("usage").filter(|u| u.is_object()) {
        res.insert("usageMetadata".into(), usage_to_gemini(usage));
    }
    Value::Object(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_gemini_uppercase_schema_and_strips_thought() {
        let req = json!({
            "request": {
                "contents": [
                    {
                        "role": "model",
                        "parts": [
                            { "thought": true, "text": "rahasia" },
                            { "functionCall": { "name": "a", "args": {} } },
                            { "functionCall": { "name": "b", "args": {} } }
                        ]
                    },
                    {
                        "role": "model",
                        "parts": [
                            { "functionResponse": { "name": "a", "response": { "output": "ok-a" } } },
                            { "functionResponse": { "name": "b", "response": "ok-b" } }
                        ]
                    },
                    { "role": "user", "parts": [{ "text": "hai" }] }
                ],
                "generationConfig": { "temperature": 0.2, "topK": 40, "maxOutputTokens": 512 },
                "tools": [{
                    "functionDeclarations": [{
                        "name": "ping",
                        "parameters": {
                            "type": "OBJECT",
                            "propertyOrdering": ["n"],
                            "properties": { "n": { "type": "INTEGER", "nullable": true, "format": "enum" } }
                        }
                    }]
                }]
            }
        });
        let out = gemini_to_openai(&req, "mock-model");
        assert!(out.get("top_k").is_none());
        let params = &out["tools"][0]["function"]["parameters"];
        assert_eq!(params["type"], "object");
        assert_eq!(params["properties"]["n"]["type"], "integer");
        assert!(params.get("propertyOrdering").is_none());
        assert!(params["properties"]["n"].get("nullable").is_none());
        assert!(params["properties"]["n"].get("format").is_none());

        let msgs = out["messages"].as_array().unwrap();
        let serialized = serde_json::to_string(msgs).unwrap();
        assert!(!serialized.contains("rahasia"));
        let tc = msgs[0]["tool_calls"].as_array().unwrap();
        assert_eq!(msgs[1]["role"], "tool");
        assert_eq!(msgs[1]["tool_call_id"], tc[0]["id"]);
        assert_eq!(msgs[1]["content"], "ok-a");
        assert_eq!(msgs[2]["tool_call_id"], tc[1]["id"]);
        assert_eq!(msgs[2]["content"], "ok-b");
    }
}
