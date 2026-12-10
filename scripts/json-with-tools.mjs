#!/usr/bin/env node
// Checks whether a chat service accepts JSON mode and tools in the same streamed
// request: the `json_with_tools` flag of the built-in provider presets
// (crates/harness/src/llm/catalog.rs).
//
// Each run sends one streamed request with response_format {"type":"json_object"} and a
// read_aloud tool, for two prompts: one that invites the tool, one that should get a
// plain JSON answer. A run passes when the service returns HTTP 200, the stream ends
// properly, and the reply is either a well-formed read_aloud call or a JSON object.
// The flag is "supported" only if every run passes.
//
// Usage (PowerShell):
//   $env:STUDYPAL_PROBE_KEY = "<your API key>"
//   node scripts/json-with-tools.mjs --url <base address> --model <model>
//                                    [--runs 3] [--thinking off|on|default] [--json out.json]
//
// --url is the chat address as entered in the app (for example
// https://open.bigmodel.cn/api/paas/v4); /chat/completions is added unless present.
// --thinking defaults to "off" on https://api.deepseek.com (as the app sends it) and to
// "default" (no switch sent) elsewhere. The key is read from STUDYPAL_PROBE_KEY and is
// never printed or written anywhere.

import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

function options(argv) {
  const result = { url: null, model: null, runs: 3, thinking: null, json: null };
  for (let i = 0; i < argv.length; i++) {
    const [flag, value] = [argv[i], argv[i + 1]];
    if (flag === "--url") result.url = value.replace(/\/+$/, "");
    else if (flag === "--model") result.model = value;
    else if (flag === "--runs") result.runs = Number.parseInt(value, 10);
    else if (flag === "--thinking") result.thinking = value;
    else if (flag === "--json") result.json = value;
    else if (flag === "--help" || flag === "-h") {
      console.log(readFileSync(fileURLToPath(import.meta.url), "utf8").split("\n").slice(1, 22).join("\n"));
      process.exit(0);
    } else throw new Error(`unknown option ${flag}`);
    i++;
  }
  if (!result.url || !result.model) throw new Error("--url and --model are required (see --help)");
  if (!(result.runs > 0)) throw new Error("--runs must be a positive number");
  const official = new URL(result.url).origin === "https://api.deepseek.com";
  result.thinking ??= official ? "off" : "default";
  if (!["off", "on", "default"].includes(result.thinking)) throw new Error("--thinking must be off, on or default");
  result.thinkingField = official ? "thinking" : thinkingField(result.url);
  return result;
}

/// Where the service reads the thinking switch, as in the presets.
function thinkingField(url) {
  const host = new URL(url).hostname;
  if (host === "dashscope.aliyuncs.com" || host.endsWith(".maas.aliyuncs.com") || host === "api.siliconflow.cn") {
    return "enable_thinking";
  }
  return "thinking";
}

function endpoint(base) {
  return base.endsWith("/chat/completions") ? base : `${base}/chat/completions`;
}

const SYSTEM =
  "You are a tutor. Always answer with one JSON object of the form " +
  '{"sentences":[{"display":"...","speech":"..."}]}. ' +
  "When the student asks you to read a passage aloud, call the read_aloud tool instead.";

const TOOL = {
  type: "function",
  function: {
    name: "read_aloud",
    description: "Read a passage aloud to the student at the given speed.",
    parameters: {
      type: "object",
      properties: {
        text: { type: "string", description: "The passage to read." },
        language: { type: "string", enum: ["zh", "en"] },
        rate: { type: "number", description: "Speed, 1.0 is normal." },
      },
      required: ["text"],
    },
  },
};

const PROMPTS = {
  tool: "请慢慢地朗读这句诗给我听：床前明月光，疑是地上霜。",
  json: "1 + 1 等于几？用一句话回答。",
};

function body(opts, prompt) {
  const request = {
    model: opts.model,
    messages: [
      { role: "system", content: SYSTEM },
      { role: "user", content: prompt },
    ],
    response_format: { type: "json_object" },
    tools: [TOOL],
    tool_choice: "auto",
    max_tokens: 1024,
    stream: true,
  };
  if (opts.thinking !== "default") {
    const on = opts.thinking === "on";
    if (opts.thinkingField === "enable_thinking") request.enable_thinking = on;
    else request.thinking = { type: on ? "enabled" : "disabled" };
  }
  return JSON.stringify(request);
}

/// One streamed request; what came back and whether it counts as a pass.
async function probe(url, key, payload) {
  const response = await fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${key}` },
    body: payload,
  });
  if (!response.ok) {
    const text = (await response.text()).replaceAll(key, "***").slice(0, 300);
    return { pass: false, why: `HTTP ${response.status}: ${text}` };
  }
  const decoder = new TextDecoder();
  let buffer = "";
  let content = "";
  let finish = null;
  let done = false;
  const calls = new Map();
  for await (const chunk of response.body) {
    buffer += decoder.decode(chunk, { stream: true });
    let newline;
    while ((newline = buffer.indexOf("\n")) >= 0) {
      const line = buffer.slice(0, newline).trim();
      buffer = buffer.slice(newline + 1);
      if (!line.startsWith("data:")) continue;
      const data = line.slice(5).trim();
      if (data === "[DONE]") {
        done = true;
        continue;
      }
      let event;
      try {
        event = JSON.parse(data);
      } catch {
        return { pass: false, why: `unreadable stream data: ${data.slice(0, 120)}` };
      }
      if (event.error) {
        return { pass: false, why: `stream error: ${JSON.stringify(event.error).replaceAll(key, "***").slice(0, 300)}` };
      }
      const choice = event.choices?.[0];
      if (!choice) continue;
      content += choice.delta?.content ?? "";
      for (const call of choice.delta?.tool_calls ?? []) {
        const index = call.index ?? 0;
        const entry = calls.get(index) ?? { name: "", args: "" };
        if (call.function?.name && !entry.name.endsWith(call.function.name)) entry.name += call.function.name;
        entry.args += call.function?.arguments ?? "";
        calls.set(index, entry);
      }
      if (choice.finish_reason) finish = choice.finish_reason;
    }
  }
  if (!done && !finish) return { pass: false, why: "the stream ended before the answer finished" };
  if (calls.size > 0) {
    for (const call of calls.values()) {
      if (call.name !== "read_aloud") return { pass: false, why: `unexpected tool ${call.name}` };
      try {
        const args = JSON.parse(call.args || "{}");
        if (typeof args.text !== "string" || !args.text) return { pass: false, why: "read_aloud without text" };
      } catch {
        return { pass: false, why: `tool arguments are not JSON: ${call.args.slice(0, 120)}` };
      }
    }
    return { pass: true, reply: "tool", finish };
  }
  try {
    const parsed = JSON.parse(content);
    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) throw new Error("not an object");
    return { pass: true, reply: "json", finish };
  } catch {
    return { pass: false, why: `the reply is neither a tool call nor a JSON object: ${content.slice(0, 160)}` };
  }
}

async function main() {
  const opts = options(process.argv.slice(2));
  const key = process.env.STUDYPAL_PROBE_KEY;
  if (!key) throw new Error("set STUDYPAL_PROBE_KEY to your API key first");
  const url = endpoint(opts.url);
  console.log(`${url} · ${opts.model} · thinking ${opts.thinking} · ${opts.runs} run(s) per prompt`);
  const results = [];
  for (const [kind, prompt] of Object.entries(PROMPTS)) {
    for (let run = 1; run <= opts.runs; run++) {
      let result;
      try {
        result = await probe(url, key, body(opts, prompt));
      } catch (error) {
        result = { pass: false, why: `request failed: ${String(error.message ?? error).replaceAll(key, "***")}` };
      }
      results.push({ prompt: kind, run, ...result });
      const detail = result.pass ? `${result.reply} (finish ${result.finish ?? "none"})` : result.why;
      console.log(`  ${kind} #${run}: ${result.pass ? "pass" : "FAIL"} · ${detail}`);
    }
  }
  const supported = results.every((r) => r.pass);
  const toolCalled = results.some((r) => r.prompt === "tool" && r.reply === "tool");
  console.log(`\njson_with_tools: ${supported ? "supported" : "not supported"}`);
  if (supported && !toolCalled) console.log("note: the model never called read_aloud; the requests were accepted, but check by hand");
  if (opts.json) {
    const report = {
      url,
      model: opts.model,
      thinking: opts.thinking,
      runs: opts.runs,
      supported,
      toolCalled,
      results,
      at: new Date().toISOString(),
    };
    writeFileSync(opts.json, JSON.stringify(report, null, 2) + "\n");
    console.log(`report written to ${opts.json}`);
  }
  process.exitCode = supported ? 0 : 1;
}

main().catch((error) => {
  console.error(String(error.message ?? error));
  process.exit(2);
});
