import assert from "node:assert/strict";
import { createServer } from "node:http";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";

// Drive real Material controls and Rust commands. Only the vendor endpoints are fixtures.
export async function providerChecks(evaluate, until, screenshot) {
  const wait = (expr) => until(() => evaluate(expr), 9000, expr);
  const select = (id, value) => evaluate(`id('${id}').value='${value}';id('${id}').onchange()`);
  const paths = {
    deepseek: ["v1/tools/asr", "v1/tools/tts"],
    zhipu: ["audio/transcriptions", "audio/speech"],
    siliconflow: ["audio/transcriptions", "audio/speech"],
    bailian: ["chat/completions", "services/aigc/multimodal-generation/generation"],
    doubao: ["api/v3/auc/bigmodel/recognize/flash", "api/v3/text-to-speech/multi_female_tuanzi_v3_uranus_bigtts/streaming"],
    compatible: ["audio/transcriptions", "audio/speech"],
  };
  const voices = {deepseek:"stella", zhipu:"tongtong", siliconflow:"FunAudioLLM/CosyVoice2-0.5B:alex", bailian:"Cherry", compatible:"alloy"};
  let respond, failure;
  const server = createServer(async (req, res) => {
    try {
      const chunks = [];
      for await (const part of req) chunks.push(part);
      await respond(req, res, Buffer.concat(chunks));
    } catch (error) {
      failure = error;
      res.writeHead(400).end();
    }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const url = "http://127.0.0.1:" + server.address().port + "/fixture";
  const pcm = Buffer.from([1, 2, 3, 4, 5, 6]);
  // Split a single JSON event across transport packets and include multiple events in one packet.
  async function fragments(res, mime, text) {
    res.setHeader("Content-Type", mime);
    res.write(text.slice(0, 12));
    await delay(10);
    res.end(text.slice(12));
  }
  function assertWav(data) {
    assert.equal(data.subarray(0, 4).toString(), "RIFF");
    assert.ok(data.length > 5000);
  }
  const options = (config, service) => ({apis:{[service]:{...config,url,key:"fixture-only"}}});
  const call = (command, args) => evaluate(`invoke(${JSON.stringify(command)},${JSON.stringify(args)}).catch(e => { throw new Error(String(e)) })`);
  // OpenCode Go: the list fills the model menu, and a question carries the session header.
  async function openCodeChecks() {
    const base = new URL("/inference/go", url).href;
    const chat = (id, name, input, effort) => ({ id, name, type: "chat", modalities: { input },
      capabilities: { reasoning: { supported: true, effort } }, limit: { context: 1000000, output: 131072 } });
    let down = false;
    const sessions = [];
    respond = (req, res, body) => {
      if (req.method === "GET") {
        assert.equal(req.url, "/inference/go/v1/models");
        assert.equal(req.headers.authorization, undefined);
        if (down) return res.writeHead(503).end();
        return res.end(JSON.stringify({ data: [
          chat("deepseek-v4.1-flash", "DeepSeek V4.1 Flash", ["text", "image/png"], ["low", "high", "max"]),
          chat("kimi-k3", "Kimi K3", ["text", "image/png"], ["max"]),
          chat("glm-5.3", "GLM-5.3", ["text"], ["low", "high", "max"]),
          { id: "vectors", type: "embedding" },
        ] }));
      }
      assert.equal(req.url, "/inference/go/openai/v1/chat/completions");
      assert.equal(req.headers.authorization, "Bearer fixture-only");
      assert.match(req.headers["user-agent"], /^StudyPal\//);
      assert.match(req.headers["x-opencode-session"], /^[\da-f]{32}$/);
      sessions.push(req.headers["x-opencode-session"]);
      const input = JSON.parse(body);
      assert.equal(input.model, "kimi-k3");
      assert.equal(input.reasoning_effort, "none");
      const reply = JSON.stringify({ sentences: [{ display: "收到。", speech: "收到。" }] });
      return fragments(res, "text/event-stream", "data: " + JSON.stringify({ choices: [{ delta: { content: reply }, finish_reason: "stop" }],
        usage: { prompt_tokens: 9, completion_tokens: 3 } }) + "\n\ndata: [DONE]\n\n");
    };
    await evaluate("settings.open('api')");
    await wait("id('settings').open");
    assert.equal(await evaluate("id('chat-provider').value"), "deepseek");
    assert.equal(await evaluate("id('go-model-field').hidden && !id('api-model-field').hidden"), true);
    await evaluate(`id('api-url').value=${JSON.stringify(base)};id('api-url').oninput()`);
    assert.equal(await evaluate("id('chat-provider').value"), "opencode");
    await wait("id('go-model-note').textContent===tr('已获取 {n} 个可用模型。',{n:3})");
    assert.equal(await evaluate("id('api-model-field').hidden && !id('go-model-field').hidden"), true);
    // The DeepSeek model does not exist here: the default takes its place.
    assert.equal(await evaluate("id('go-model').value"), "deepseek-v4.1-flash");
    const options = await evaluate("[...id('go-model').options].map(o=>[o.value,o.displayText])");
    assert.ok(options.some(([value, label]) => value === "glm-5.3" && label.includes("只能看文字")), JSON.stringify(options));
    assert.ok(!options.some(([value]) => value === "vectors"));
    await select("go-model", "kimi-k3");
    await evaluate("id('api-key').value='fixture-only';id('api-key').oninput()");
    await screenshot("opencode-light");
    await evaluate("document.documentElement.dataset.theme='dark'");
    await delay(200);
    await screenshot("opencode-dark");
    await evaluate("id('go-model').show?.();document.documentElement.dataset.theme='light'");
    await delay(400);
    await screenshot("opencode-menu");
    await evaluate("id('go-model').close?.()");
    await evaluate("id('check-api').click()");
    await wait("id('api-feedback').textContent===tr('服务已响应，连接成功。')");
    // The list may be unavailable: the last one stays, and it says so.
    down = true;
    await evaluate("id('refresh-models').click()");
    await wait("id('go-model-note').textContent===tr('暂时获取不到最新列表，可以先用这里列出的模型。')");
    assert.equal(await evaluate("id('go-model').value"), "kimi-k3");
    down = false;
    await evaluate("settings.save()");
    await wait("id('save-note').textContent===tr('设置已保存')");
    await evaluate("id('close-settings').click()");
    await wait("!id('settings').open && models.model?.id==='kimi-k3'");
    assert.deepEqual(await evaluate("models.models.map(m=>m.id)"), ["kimi-k3", "deepseek-v4.1-flash", "glm-5.3"]);
    assert.equal(await evaluate("id('model-pick').textContent.trim()"), "Kimi K3思考关闭");
    await evaluate("models.open()");
    assert.deepEqual(await evaluate("[id('effort-range').max, id('effort-range').disabled, document.querySelectorAll('.slide s').length]"), ["1", false, 2]);
    await delay(300);
    await screenshot("opencode-picker");
    await evaluate("id('picker').hidePopover()");
    // Two questions of one chat share a session; another chat has its own.
    sessions.length = 0;
    for (const text of ["第一问", "第二问"]) {
      const before = sessions.length;
      await evaluate(`id('prompt').value='${text}';submitChat()`);
      await until(() => sessions.length > before, 9000, "The question was not sent");
      await wait("!pending && !textJob");
    }
    assert.equal(new Set(sessions).size, 1);
    // A picture is not sent to a model that cannot see it.
    await evaluate("models.setModel(models.models.find(m=>m.id==='glm-5.3'))");
    const sent = sessions.length;
    await evaluate("draftFiles.push({id:makeId(),name:'a.png',images:['data:image/png;base64,AA=='],text:''});id('prompt').value='看图';submitChat()");
    await delay(300);
    assert.equal(sessions.length, sent);
    assert.equal(await evaluate("id('prompt').value"), "看图");
    await evaluate("draftFiles.length=0;id('picker').hidePopover();id('prompt').value=''");
    console.log("OpenCode Go: provider, fetched model list, offline note, session header, thinking levels and text-only models passed.");
  }
  try {
    await evaluate("localStorage.clear();storeLocal('prefs',{apis:{asr:{url:'https://previous.invalid/v1',model:'previous'}}});location.reload()");
    await wait("Boolean(document.getElementById('profile')?.onclick)");
    await evaluate("settings.open('api')");
    await wait("id('settings').open");
    assert.equal(await evaluate("id('speech-provider-field').hidden"), true);
    await select("api-service", "asr");
    assert.equal(await evaluate("id('speech-provider').value"), "compatible");
    assert.equal(await evaluate("id('api-model').value"), "previous");
    for (const [provider, [asrPath, ttsPath]] of Object.entries(paths)) {
      await select("api-service", "asr");
      await select("speech-provider", provider);
      const asr = await evaluate("settings.draftApis.asr");
      assert.equal(asr.provider, provider);
      const keyHeader = (headers) => {
        assert.equal(headers.authorization, provider === "doubao" ? undefined : "Bearer fixture-only");
        assert.equal(headers["x-api-key"], provider === "doubao" ? "fixture-only" : undefined);
      };
      respond = (req, res, body) => {
        assert.equal(req.url, "/fixture/" + asrPath);
        keyHeader(req.headers);
        res.setHeader("Content-Type", "application/json");
        if (provider === "doubao") {
          const input = JSON.parse(body);
          assert.equal(input.request.model_name, "bigmodel");
          assertWav(Buffer.from(input.audio.data, "base64"));
          assert.equal(req.headers["x-api-sequence"], "-1");
          assert.match(req.headers["x-api-request-id"], /^[\da-f-]{36}$/i);
          assert.equal(req.headers["x-api-resource-id"], "volc.bigasr.auc_turbo");
          res.setHeader("X-Api-Status-Code", "20000000");
          res.end(JSON.stringify({result:{text:"小派"}}));
        } else if (provider === "bailian") {
          const input = JSON.parse(body);
          assert.equal(input.model, "qwen3-asr-flash");
          const data = input.messages[0].content[0].input_audio.data;
          assert.ok(data.startsWith("data:audio/wav;base64,"));
          assertWav(Buffer.from(data.split(",")[1], "base64"));
          res.end(JSON.stringify({choices:[{message:{content:"小派"}}]}));
        } else {
          assert.match(req.headers["content-type"], /multipart\/form-data/);
          assert.ok(body.includes('name="file"') && body.includes("RIFF"));
          assert.equal(body.includes('name="model"'), provider !== "deepseek");
          if (asr.model) assert.ok(body.includes(asr.model));
          res.end(JSON.stringify({text:"小派"}));
        }
      };
      if (provider === "compatible") asr.model = "local-asr";
      await call("check_service", {service:"asr",options:options(asr,"asr")});
      await select("api-service", "tts");
      await select("speech-provider", provider);
      const tts = await evaluate("settings.draftApis.tts");
      if (provider === "compatible") tts.model = "local-tts";
      assert.equal(await evaluate("settings.draftApis.asr.provider"), provider);
      respond = async (req, res, body) => {
        keyHeader(req.headers);
        assert.equal(req.url, "/fixture/" + ttsPath);
        const input = JSON.parse(body);
        if (provider === "bailian") {
          assert.equal(req.headers["x-dashscope-sse"], "enable");
          assert.equal(input.input.voice, voices.bailian);
          assert.equal(input.model, "qwen3-tts-flash");
          assert.ok(input.input.text);
          await fragments(res, "text/event-stream", 'data: {"output":{"audio":{"data":"AQID"}}}\n\ndata: {"status_code":200,"code":"","output":{"audio":{"data":"BAUG"},"finish_reason":"stop"}}\n\n');
        } else if (provider === "doubao") {
          assert.ok(input.text);
          assert.equal(input.model_id, "doubao-seed-tts-3.0");
          assert.deepEqual(input.output_format, {format:"pcm",sample_rate:24000});
          await fragments(res, "application/x-ndjson", '{"event":"ready"}\n{"event":"audio","audio":"AQIDBAUG"}\n{"event":"final","is_final":true}');
        } else {
          if (provider === "deepseek") {
            assert.deepEqual(Object.keys(input).sort(), ["format","text","voice_id"]);
            assert.equal(input.voice_id, voices.deepseek);
            assert.equal(input.format, "pcm");
          } else {
            assert.equal(input.voice, voices[provider]);
            assert.equal(input.response_format, "pcm");
            assert.equal(input.model, tts.model);
            if (provider === "siliconflow") assert.equal(input.sample_rate, 24000);
          }
          res.setHeader("Content-Type", "audio/pcm");
          res.end(pcm);
        }
      };
      const audio = () => call("preview_voice", {options:options(tts,"tts")});
      assert.equal(await audio(), pcm.toString("base64"));
      if (provider === "bailian" || provider === "doubao") {
        respond = (_req, res) => provider === "bailian"
          ? fragments(res, "text/event-stream", 'data: {"output":{"audio":{"data":"AQIDBAUG"}}}\n\n')
          : fragments(res, "application/x-ndjson", '{"event":"audio","audio":"AQIDBAUG"}\n');
        await assert.rejects(audio, /提前结束/);
      }
      if (provider === "doubao") {
        respond = (_req, res) => res.writeHead(200, {"X-Api-Status-Code":"45000000"}).end("{}");
        await assert.rejects(() => call("check_service", {service:"asr",options:options(asr,"asr")}), /45000000/);
      }
    }
    await select("speech-provider", "bailian");
    await select("api-service", "asr");
    await select("speech-provider", "zhipu");
    await evaluate("settings.controls.voice.value='Serena';settings.save()");
    await wait("id('save-note').textContent===tr('设置已保存')");
    await evaluate("location.reload()");
    await wait("Boolean(document.getElementById('profile')?.onclick)");
    const saved = await evaluate("({apis:readPrefs().apis,voice:readPrefs().voice})");
    assert.equal(saved.apis.asr.provider, "zhipu");
    assert.equal(saved.apis.tts.provider, "bailian");
    assert.equal(saved.voice, "Serena");
    assert.equal(saved.apis.chat.model, "deepseek-flash");
    console.log("Six ASR and TTS protocols, credentials, split streams, error responses, migration and independent saved providers passed.");
    await openCodeChecks();
    if (process.env.STUDYPAL_TEST_LOCAL_SPEECH_URL) {
      const base = new URL(process.env.STUDYPAL_TEST_LOCAL_SPEECH_URL);
      assert.equal(base.hostname, "127.0.0.1");
      const ep = (model) => ({provider:"compatible",url:base.href,model,key:"fixture-only"});
      const options = {apis:{asr:ep("sensevoice"),tts:ep("vits")}};
      await call("check_service", {service:"asr", options});
      const encoded = await call("preview_voice", {options});
      assert.ok(Buffer.from(encoded, "base64").length > 24000);
      console.log("Local recognition and 24 kHz speech preview passed in the desktop app.");
    }
  } finally {
    server.close();
    if (failure) throw failure;
  }
}
