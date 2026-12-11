#!/usr/bin/env node
// Measures how fast a chat service starts answering the app's real requests.
//
// It sends the recorded 0.2.0 request bodies (tests/fixtures/baseline-0.2.0) unchanged,
// several times each, and reports the median and 90th percentile of:
//   first token     time until the first piece of answer text arrives
//   first sentence  time until the first complete {"display","speech"} sentence has
//                   arrived, which is when the app shows it and starts speaking
//   total           time until the answer is complete
// Speech synthesis, recognition and the camera are not included.
//
// Usage (PowerShell):
//   $env:STUDYPAL_LATENCY_KEY = "<your API key>"
//   node scripts/first-token-latency.mjs [--runs 20] [--url https://api.deepseek.com]
//                                        [--model <name>] [--cases a,b] [--json out.json]
//
// The key is read from STUDYPAL_LATENCY_KEY (or DEEPSEEK_API_KEY) and is never printed
// or written anywhere. Requests with pictures are skipped unless named in --cases: the
// recorded pictures are tiny placeholders that a vision model would reject.

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const DEFAULT_CASES = ["text-style-auto", "text-english", "text-history", "live-no-image", "live-example"];
const FIXTURES = join(dirname(fileURLToPath(import.meta.url)), "..", "tests", "fixtures", "baseline-0.2.0");

function options(argv) {
  const result = { runs: 20, url: "https://api.deepseek.com", model: null, cases: null, json: null };
  for (let i = 0; i < argv.length; i++) {
    const [flag, value] = [argv[i], argv[i + 1]];
    if (flag === "--runs") result.runs = Number.parseInt(value, 10);
    else if (flag === "--url") result.url = value.replace(/\/+$/, "");
    else if (flag === "--model") result.model = value;
    else if (flag === "--cases") result.cases = value.split(",").map((s) => s.trim()).filter(Boolean);
    else if (flag === "--json") result.json = value;
    else if (flag === "--help" || flag === "-h") {
      console.log(readFileSync(fileURLToPath(import.meta.url), "utf8").split("\n").slice(1, 20).join("\n"));
      process.exit(0);
    } else throw new Error(`unknown option ${flag}`);
    i++;
  }
  if (!(result.runs > 0)) throw new Error("--runs must be a positive number");
  return result;
}

function endpoint(base) {
  return base.endsWith("/chat/completions") ? base : `${base}/chat/completions`;
}

/// The first complete sentence object in the streamed JSON text, as the app sees it.
const SENTENCE = /"speech"\s*:\s*"(?:[^"\\]|\\.)*"\s*\}/;

async function measure(url, key, body) {
  const start = performance.now();
  const response = await fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${key}` },
    body,
  });
  if (!response.ok) {
    const text = (await response.text()).slice(0, 300);
    throw new Error(`HTTP ${response.status}: ${text}`);
  }
  const decoder = new TextDecoder();
  let buffer = "";
  let content = "";
  let firstToken = null;
  let firstSentence = null;
  let done = false;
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
      const event = JSON.parse(data);
      if (event.error) throw new Error(`stream error: ${JSON.stringify(event.error).slice(0, 300)}`);
      const delta = event.choices?.[0]?.delta?.content;
      if (typeof delta === "string" && delta.length > 0) {
        firstToken ??= performance.now() - start;
        content += delta;
        if (firstSentence === null && SENTENCE.test(content)) firstSentence = performance.now() - start;
      }
    }
  }
  if (!done) throw new Error("the stream ended without [DONE]");
  return { firstToken, firstSentence, total: performance.now() - start };
}

function percentile(values, p) {
  const sorted = values.filter((v) => v !== null).sort((a, b) => a - b);
  if (sorted.length === 0) return null;
  const rank = (p / 100) * (sorted.length - 1);
  const low = Math.floor(rank);
  const high = Math.ceil(rank);
  return sorted[low] + (sorted[high] - sorted[low]) * (rank - low);
}

const ms = (v) => (v === null ? "—" : `${Math.round(v)} ms`);

function summary(samples) {
  const pick = (k) => samples.map((s) => s[k]);
  return Object.fromEntries(
    ["firstToken", "firstSentence", "total"].map((k) => [k, { median: percentile(pick(k), 50), p90: percentile(pick(k), 90) }]),
  );
}

async function main() {
  const opts = options(process.argv.slice(2));
  const key = process.env.STUDYPAL_LATENCY_KEY || process.env.DEEPSEEK_API_KEY;
  if (!key) throw new Error("set STUDYPAL_LATENCY_KEY to your API key first");
  const available = readdirSync(FIXTURES)
    .filter((f) => f.endsWith(".request.json"))
    .map((f) => f.slice(0, -".request.json".length));
  const names = opts.cases ?? DEFAULT_CASES;
  const url = endpoint(opts.url);
  console.log(`StudyPal first-token latency · ${url} · ${opts.runs} runs per case`);
  const report = { url, runs: opts.runs, model: opts.model, node: process.version, at: new Date().toISOString(), cases: {} };
  const all = [];
  for (const name of names) {
    if (!available.includes(name)) throw new Error(`no recorded request named ${name}`);
    let body = readFileSync(join(FIXTURES, `${name}.request.json`), "utf8");
    if (!opts.cases && body.includes('"image_url"')) {
      console.log(`skip ${name}: it carries placeholder pictures`);
      continue;
    }
    if (opts.model) {
      const value = JSON.parse(body);
      value.model = opts.model;
      body = JSON.stringify(value);
    }
    const samples = [];
    const failures = [];
    for (let run = 0; run < opts.runs; run++) {
      try {
        samples.push(await measure(url, key, body));
      } catch (error) {
        failures.push(String(error.message ?? error));
      }
      process.stdout.write(`\r${name}: ${run + 1}/${opts.runs}`);
    }
    process.stdout.write("\n");
    const result = summary(samples);
    report.cases[name] = { ok: samples.length, failed: failures.length, ...result, failures: failures.slice(0, 3) };
    all.push(...samples);
    console.log(
      `  first token ${ms(result.firstToken.median)} (P90 ${ms(result.firstToken.p90)}) · ` +
        `first sentence ${ms(result.firstSentence.median)} (P90 ${ms(result.firstSentence.p90)}) · ` +
        `total ${ms(result.total.median)} · ${failures.length} failed`,
    );
    for (const failure of failures.slice(0, 3)) console.log(`  failed: ${failure}`);
  }
  report.overall = summary(all);
  console.log(
    `overall: first token ${ms(report.overall.firstToken.median)} (P90 ${ms(report.overall.firstToken.p90)}) · ` +
      `first sentence ${ms(report.overall.firstSentence.median)} (P90 ${ms(report.overall.firstSentence.p90)})`,
  );
  if (opts.json) writeFileSync(opts.json, JSON.stringify(report, null, 2) + "\n");
}

main().catch((error) => {
  console.error(String(error.message ?? error));
  process.exit(1);
});
