#!/usr/bin/env node
// Runs the golden question set (tests/golden) against a chat service and writes a JSON
// report, so a new version can be compared side by side with this one.
//
// For every question it sends the recorded request body and measures:
//   first token     time until the first piece of answer text arrives
//   first sentence  time until the first complete {"display","speech"} sentence has
//                   arrived, which is when the app shows it and starts speaking
//   total           time until the answer is complete
//   tokens          input, cached and output tokens, when the service reports them
//   parses          whether the answer is sentence JSON: an object whose "sentences" is
//                   a non-empty array of objects with string "display" and "speech";
//                   checked as it stands and after the repair the app applies first
//                   (LaTeX backslashes such as \( are not valid JSON escapes)
// and keeps the answer text. Speech, recognition and the camera are not included.
//
// Usage (PowerShell):
//   $env:STUDYPAL_GOLDEN_KEY = "<your API key>"
//   node scripts/golden-run.mjs [--out report.json] [--runs 1] [--cases a,b]
//                               [--url https://api.deepseek.com] [--model <name>] [--usage]
//
// --out      where to write the report (default: a new file in the system temp folder,
//            never inside the repository unless you choose so)
// --runs     times to send each question (default 1)
// --cases    only these questions (names without .request.json)
// --url      another OpenAI-compatible service; DeepSeek's "thinking" field is then
//            removed, since other services do not know it
// --model    send this model instead of the recorded one
// --usage    add stream_options.include_usage, for services that report tokens only
//            when asked (the body then differs from the app's; the report says so)
//
// The key is read from STUDYPAL_GOLDEN_KEY (or STUDYPAL_LATENCY_KEY, DEEPSEEK_API_KEY). It
// is never printed or written anywhere, and is masked if a service echoes it back.

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const GOLDEN = join(dirname(fileURLToPath(import.meta.url)), "..", "tests", "golden");
const OFFICIAL = "https://api.deepseek.com";

export function options(argv) {
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  const result = {
    out: join(tmpdir(), `studypal-golden-${stamp}.json`),
    runs: 1,
    cases: null,
    url: OFFICIAL,
    model: null,
    usage: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const [flag, value] = [argv[i], argv[i + 1]];
    if (flag === "--usage") {
      result.usage = true;
      continue;
    }
    if (flag === "--help" || flag === "-h") {
      console.log(readFileSync(fileURLToPath(import.meta.url), "utf8").split("\n").slice(1, 35).join("\n"));
      process.exit(0);
    }
    if (value === undefined) throw new Error(`${flag} needs a value`);
    if (flag === "--out") result.out = resolve(value);
    else if (flag === "--runs") result.runs = Number.parseInt(value, 10);
    else if (flag === "--cases") result.cases = value.split(",").map((s) => s.trim()).filter(Boolean);
    else if (flag === "--url") result.url = value.replace(/\/+$/, "");
    else if (flag === "--model") result.model = value;
    else throw new Error(`unknown option ${flag}`);
    i++;
  }
  if (!(result.runs > 0)) throw new Error("--runs must be a positive number");
  return result;
}

function endpoint(base) {
  return base.endsWith("/chat/completions") ? base : `${base}/chat/completions`;
}

function isOfficial(base) {
  try {
    const url = new URL(base);
    return url.protocol === "https:" && url.hostname === "api.deepseek.com" && (url.port === "" || url.port === "443");
  } catch {
    return false;
  }
}

/// The first complete sentence object in the streamed JSON text, as the app sees it.
const SENTENCE = /"speech"\s*:\s*"(?:[^"\\]|\\.)*"\s*\}/;

/// What the app does before parsing (src/reply_json.rs `repair`), as far as it decides
/// whether the text parses: a backslash that does not start a valid JSON escape (LaTeX
/// such as `\(` or `\frac`) is kept as a literal backslash, and raw control characters
/// inside strings are escaped.
export function repair(raw) {
  let out = "";
  let inString = false;
  for (let i = 0; i < raw.length; i++) {
    const c = raw[i];
    if (!inString) {
      inString = c === '"';
      out += c;
    } else if (c === '"') {
      inString = false;
      out += c;
    } else if (c === "\\") {
      const next = raw[i + 1];
      if (next === undefined) {
        out += c;
        break;
      }
      const valid = '"\\/bfnrt'.includes(next) || (next === "u" && /^[0-9a-fA-F]{4}/.test(raw.slice(i + 2, i + 6)));
      if (valid) {
        out += c + next;
        i++;
      } else {
        out += "\\\\";
      }
    } else if (c === "\n") out += "\\n";
    else if (c === "\r") out += "\\r";
    else if (c === "\t") out += "\\t";
    else if (c.charCodeAt(0) < 0x20) out += `\\u${c.charCodeAt(0).toString(16).padStart(4, "0")}`;
    else out += c;
  }
  return out;
}

function sentencesIn(text) {
  try {
    const list = JSON.parse(text)?.sentences;
    if (!Array.isArray(list) || list.length === 0) return null;
    const good = list.every((s) => s && typeof s.display === "string" && typeof s.speech === "string");
    return good ? list.length : null;
  } catch {
    return null;
  }
}

/// Whether an answer is sentence JSON as it stands (`parses`) and after the app's repair
/// (`parsesInApp`, what decides whether the app can show it), and how many sentences.
export function parseSentences(text) {
  const strict = sentencesIn(text);
  const repaired = strict ?? sentencesIn(repair(text));
  return { parses: strict !== null, parsesInApp: repaired !== null, sentences: repaired ?? 0 };
}

export function body(text, opts) {
  const value = JSON.parse(text);
  if (opts.model) value.model = opts.model;
  if (!isOfficial(opts.url)) delete value.thinking;
  if (opts.usage) value.stream_options = { include_usage: true };
  return JSON.stringify(value);
}

function mask(text, key) {
  return key ? String(text).split(key).join("***") : String(text);
}

export async function ask(url, key, payload) {
  const start = performance.now();
  const response = await fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${key}` },
    body: payload,
  });
  if (!response.ok) {
    const text = (await response.text()).slice(0, 300);
    throw new Error(`HTTP ${response.status}: ${text}`);
  }
  const decoder = new TextDecoder();
  let buffer = "";
  let answer = "";
  let firstToken = null;
  let firstSentence = null;
  let usage = null;
  let finish = null;
  let done = false;
  const handle = (line) => {
    if (!line.startsWith("data:")) return;
    const data = line.slice(5).trim();
    if (data === "[DONE]") {
      done = true;
      return;
    }
    const event = JSON.parse(data);
    if (event.error) throw new Error(`stream error: ${JSON.stringify(event.error).slice(0, 300)}`);
    if (event.usage) usage = event.usage;
    const choice = event.choices?.[0];
    if (choice?.finish_reason) finish = choice.finish_reason;
    const delta = choice?.delta?.content;
    if (typeof delta === "string" && delta.length > 0) {
      firstToken ??= performance.now() - start;
      answer += delta;
      if (firstSentence === null && SENTENCE.test(answer)) firstSentence = performance.now() - start;
    }
  };
  for await (const chunk of response.body) {
    buffer += decoder.decode(chunk, { stream: true });
    let newline;
    while ((newline = buffer.indexOf("\n")) >= 0) {
      const line = buffer.slice(0, newline).trim();
      buffer = buffer.slice(newline + 1);
      handle(line);
    }
  }
  if (buffer.trim()) handle(buffer.trim());
  if (!done && finish === null) throw new Error("the stream ended before the answer was complete");
  const tokens = usage
    ? {
        input: usage.prompt_tokens ?? null,
        cached: usage.prompt_cache_hit_tokens ?? usage.prompt_tokens_details?.cached_tokens ?? null,
        output: usage.completion_tokens ?? null,
      }
    : { input: null, cached: null, output: null };
  return {
    ok: true,
    firstToken,
    firstSentence,
    total: performance.now() - start,
    tokens,
    finish,
    ...parseSentences(answer),
    answer,
  };
}

function percentile(values, p) {
  const sorted = values.filter((v) => typeof v === "number").sort((a, b) => a - b);
  if (sorted.length === 0) return null;
  const rank = (p / 100) * (sorted.length - 1);
  const low = Math.floor(rank);
  const high = Math.ceil(rank);
  return sorted[low] + (sorted[high] - sorted[low]) * (rank - low);
}

export function summary(runs) {
  const ok = runs.filter((r) => r.ok);
  const pick = (f) => ok.map(f);
  const stat = (values) => ({ median: percentile(values, 50), p90: percentile(values, 90) });
  const sum = (values) => values.reduce((a, v) => a + (typeof v === "number" ? v : 0), 0);
  return {
    runs: runs.length,
    failed: runs.length - ok.length,
    firstToken: stat(pick((r) => r.firstToken)),
    firstSentence: stat(pick((r) => r.firstSentence)),
    total: stat(pick((r) => r.total)),
    inputTokens: sum(pick((r) => r.tokens.input)),
    outputTokens: sum(pick((r) => r.tokens.output)),
    parseRate: ok.length ? ok.filter((r) => r.parses).length / ok.length : null,
    appParseRate: ok.length ? ok.filter((r) => r.parsesInApp).length / ok.length : null,
  };
}

const ms = (v) => (v === null ? "-" : `${Math.round(v)} ms`);
const pct = (v) => (v === null ? "-" : `${Math.round(v * 100)}%`);

async function main() {
  const opts = options(process.argv.slice(2));
  const key = process.env.STUDYPAL_GOLDEN_KEY || process.env.STUDYPAL_LATENCY_KEY || process.env.DEEPSEEK_API_KEY;
  if (!key) throw new Error("set STUDYPAL_GOLDEN_KEY to your API key first");
  const available = readdirSync(GOLDEN)
    .filter((f) => f.endsWith(".request.json"))
    .map((f) => f.slice(0, -".request.json".length))
    .sort();
  const names = opts.cases ?? available;
  for (const name of names) if (!available.includes(name)) throw new Error(`no golden question named ${name}`);
  const url = endpoint(opts.url);
  console.log(`StudyPal golden set · ${url} · ${names.length} questions × ${opts.runs}`);
  const report = {
    tool: "golden-run",
    at: new Date().toISOString(),
    url,
    model: opts.model,
    runs: opts.runs,
    usageRequested: opts.usage,
    bodyChanged: Boolean(opts.model || opts.usage || !isOfficial(opts.url)),
    node: process.version,
    cases: {},
  };
  const all = [];
  for (const name of names) {
    const payload = body(readFileSync(join(GOLDEN, `${name}.request.json`), "utf8"), opts);
    const runs = [];
    for (let run = 0; run < opts.runs; run++) {
      try {
        runs.push(await ask(url, key, payload));
      } catch (error) {
        runs.push({ ok: false, error: mask(error.message ?? error, key) });
      }
    }
    const result = summary(runs);
    report.cases[name] = { ...result, results: runs };
    all.push(...runs);
    const last = runs[runs.length - 1];
    const note = last.ok
      ? last.parses
        ? "JSON ok"
        : last.parsesInApp
          ? "JSON ok after the app's repair"
          : "JSON broken"
      : `failed: ${last.error.slice(0, 120)}`;
    console.log(
      `${name}: first token ${ms(result.firstToken.median)} · first sentence ${ms(result.firstSentence.median)} · ` +
        `total ${ms(result.total.median)} · ${note}`,
    );
  }
  report.overall = summary(all);
  const o = report.overall;
  console.log(
    `overall: first token ${ms(o.firstToken.median)} (P90 ${ms(o.firstToken.p90)}) · ` +
      `first sentence ${ms(o.firstSentence.median)} (P90 ${ms(o.firstSentence.p90)}) · ` +
      `JSON ${pct(o.parseRate)} (after the app's repair ${pct(o.appParseRate)}) · ${o.failed} failed · ` +
      `${o.inputTokens} in / ${o.outputTokens} out tokens`,
  );
  writeFileSync(opts.out, mask(JSON.stringify(report, null, 2), key) + "\n");
  console.log(`report: ${opts.out}`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    const key = process.env.STUDYPAL_GOLDEN_KEY || process.env.STUDYPAL_LATENCY_KEY || process.env.DEEPSEEK_API_KEY;
    console.error(mask(error.message ?? error, key));
    process.exit(1);
  });
}
