import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";

// The model picker, and the thinking and tool steps of a reply. The turns are replayed as
// backend events on an isolated profile: no model, key, microphone or camera.
export async function stepChecks(evaluate, until, cdp, screenshot) {
  const wait = (expression, label) => until(() => evaluate(expression), 12000, label || expression);
  const ready = "typeof models==='object' && !!models.model && !!id('profile').onclick";
  const key = async (name, code = 0) => {
    for (const type of ["keyDown", "keyUp"])
      await cdp("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: code });
  };
  const size = (width, height) =>
    cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  await evaluate("localStorage.clear();location.reload()");
  await delay(500);
  await wait(ready, "Model picker did not load");

  // The mark must not cover the title in a low window.
  for (const [width, height] of [[1180, 780], [900, 620], [760, 570]]) {
    await size(width, height);
    await delay(150);
    const gap = await evaluate(`(() => {
      const bottom = document.querySelector(".hero-mark img").getBoundingClientRect().bottom;
      return document.querySelector(".welcome h1").getBoundingClientRect().top - bottom;
    })()`);
    assert.ok(gap >= 0, `The mark covers the title at ${width}×${height}: ${gap}`);
    await screenshot("home-" + height);
  }
  await size(1180, 780);
  await delay(300); // Resizing closes open panels.

  // DeepSeek Flash offers four levels. The choice is saved for this chat and the next one.
  assert.equal(await evaluate("id('model-pick').textContent.trim()"), "DeepSeek Flash思考关闭");
  await evaluate("id('model-pick').click()");
  await wait("id('picker').matches(':popover-open') && document.activeElement===id('effort-range')", "Slider did not take the focus");
  for (let i = 0; i < 2; i++) await key("ArrowRight", 39);
  assert.equal(await evaluate("id('picker-level').textContent"), "思考强度 高");
  await delay(350);
  await screenshot("picker");
  await evaluate("id('picker-model').click()");
  await wait("id('model-list').matches(':popover-open')");
  assert.ok(await evaluate(`(() => {
    const inside = (e) => { const r=e.getBoundingClientRect(); return r.left>=0 && r.top>=0 && r.right<=innerWidth && r.bottom<=innerHeight; };
    return inside(id("picker")) && inside(id("model-list"));
  })()`), "The picker leaves the window");
  await screenshot("models");
  await evaluate("id('model-list').lastElementChild.click()");
  await wait("id('settings').open && settings.section==='api'", "The list did not open the API settings");
  await evaluate("id('close-settings').click()");
  await wait("!id('settings').open");
  await evaluate("historyQueue.then(() => true)");
  assert.deepEqual(await evaluate("invoke('conversation_settings',{id:'a chat that is not saved yet'})"), { model: "", effort: "high" });

  // A service without adjustable thinking locks the slider.
  await evaluate("prefs.apis.chat={url:'http://127.0.0.1:9/v1',model:'fixture-chat'}; models.load()");
  await wait("models.model.id==='fixture-chat'");
  assert.equal(await evaluate("id('model-pick').textContent.trim()"), "fixture-chat");
  await evaluate("models.open()");
  assert.ok(await evaluate("id('effort-range').disabled && id('picker').classList.contains('locked')"));
  await screenshot("picker-locked");
  await evaluate("id('picker').hidePopover(); prefs=readPrefs(); models.load()");
  await wait("models.model.id==='deepseek-flash' && models.effort==='high'");

  // Thinking, a tool, more thinking, then the answer.
  await evaluate(`addUser("第 57 页第 2 题怎么做？",[]);
    answerEvent("reasoning",{delta:"先看**题目**在哪一页。"});
    answerEvent("reasoning",{delta:"要读第 57 页。"})`);
  await wait("document.querySelector('.step.think')?.dataset.state==='run'");
  assert.equal(await evaluate("document.querySelector('.step-label').textContent"), "正在思考");
  assert.ok(await evaluate("id('app').classList.contains('thinking') && !document.querySelector('.thinking-label')"));
  await evaluate("document.querySelector('.step-head').click()");
  await wait("document.querySelector('.step-body').textContent.includes('要读第 57 页') && !!document.querySelector('.step-body strong')");
  await screenshot("thinking");
  await evaluate(`answerEvent("reasoning_done",{ms:3000,tokens:20});
    answerEvent("tool_started",{call_id:"c1",name:"read_pdf",title:"读取 讲义.pdf 第 57 页",file:"讲义.pdf",args:{pages:"57"},args_preview:'{"pages":"57"}'})`);
  assert.deepEqual(await evaluate("[...document.querySelectorAll('.step')].map(s=>s.dataset.state)"), ["done", "run"]);
  assert.equal(await evaluate("document.querySelector('.step.tool .step-label').textContent"), "读取 讲义.pdf 第 57 页");
  assert.equal(await evaluate("document.querySelector('.step-label').textContent"), "已思考 3 秒");
  assert.ok(await evaluate("document.querySelector('.step-body').hidden"), "Finished thinking stayed open");
  await screenshot("tool");
  await evaluate(`answerEvent("tool_finished",{call_id:"c1",ok:true,ms:800,summary:"已完成",card:null});
    answerEvent("reasoning",{delta:"再代入端点。"});
    answerEvent("answer",{text:"先求出区间两端的值。",ms:900})`);
  assert.deepEqual(await evaluate("[...document.querySelectorAll('.step')].map(s=>s.dataset.state)"), ["done", "done", "done"]);
  assert.equal(await evaluate("document.querySelector('.message.assistant .bubble').textContent.trim()"), "先求出区间两端的值。");
  await evaluate("finishTurn(); historyQueue.then(() => true)");
  assert.ok(await evaluate("!document.querySelector('.reply-actions').hidden"));
  await evaluate("document.querySelector('.step.tool .step-head').click()");
  assert.match(await evaluate("document.querySelector('.step.tool .step-body').textContent"), /讲义\.pdf.*57.*0\.8 秒/s);
  await screenshot("answer");

  // Failures keep to an icon until the step is opened; a stop keeps what was thought.
  await evaluate(`addUser("第 92 页呢？",[]);
    answerEvent("tool_started",{call_id:"c2",name:"read_pdf",file:"讲义.pdf",args:{pages:"92"},title:""});
    answerEvent("tool_finished",{call_id:"c2",ok:false,ms:300,summary:"这份讲义只有 86 页，没有第 92 页。",error:{code:"page_out_of_range",params:{page:92,total:86},message:"这份讲义只有 86 页，没有第 92 页。"}});
    answerEvent("reasoning",{delta:"没有这一页"}); stopAnswer()`);
  assert.deepEqual(await evaluate("[...[...document.querySelectorAll('.message.assistant')].at(-1).querySelectorAll('.step')].map(s=>s.dataset.state)"), ["fail", "stop"]);
  await evaluate("[...document.querySelectorAll('.step[data-state=fail] .step-head')].at(-1).click()");
  assert.ok((await evaluate("document.querySelector('.step[data-state=fail] .step-body').textContent")).includes("只有 86 页，没有第 92 页"));
  assert.ok(await evaluate("[...document.querySelectorAll('.message.assistant')].at(-1).querySelector('.bubble').hidden"));
  await screenshot("failed");

  // More than three steps fold into one line.
  await evaluate(`addUser("看完第 21 到 80 页。",[]);
    for (let i=0;i<4;i++) {
      answerEvent("reasoning",{delta:"想一想。"}); answerEvent("reasoning_done",{ms:2000});
      answerEvent("tool_started",{call_id:"m"+i,name:"read_pdf",title:"读取 讲义.pdf 第 "+(21+i*15)+" 页",file:"讲义.pdf",args_preview:JSON.stringify({pages:String(21+i*15)})});
      if (i<3) answerEvent("tool_finished",{call_id:"m"+i,ok:true,ms:500,summary:"已完成"});
    }`);
  const last = "[...document.querySelectorAll('.message.assistant')].at(-1)";
  assert.equal(await evaluate(last + ".querySelector('.fold .step-label').textContent"), "前面 6 步已完成");
  assert.equal(await evaluate(last + ".querySelectorAll('.step:not(.fold)').length"), 2);
  await screenshot("many-running");
  await evaluate(`answerEvent("tool_finished",{call_id:"m3",ok:true,ms:500,summary:"已完成"}); answerEvent("answer",{text:"找到三道例题。",ms:9}); finishTurn()`);
  assert.equal(await evaluate(last + ".querySelector('.fold .step-label').textContent"), "已思考 8 秒，用了 4 次工具");
  await evaluate(last + ".querySelector('.fold .step-head').click()");
  assert.equal(await evaluate(last + ".querySelectorAll('.folded .step').length"), 8);
  await screenshot("many-open");

  // Saved with the chat: states and times, never thinking text or file names.
  await evaluate("historyQueue.then(() => true)");
  const saved = await evaluate("JSON.stringify(current.messages.map(m=>m.steps))");
  assert.ok(!/讲义|题目|端点/.test(saved), saved);
  const chat = await evaluate("current.id");
  await evaluate("setLanguage('en'); location.reload()");
  await delay(500);
  await wait(ready);
  await wait("chats.size>0");
  await evaluate("switchChat(" + JSON.stringify(chat) + ")");
  await wait("document.querySelectorAll('.message.assistant').length===3", "The chat did not reopen");
  assert.equal(await evaluate("id('model-pick').textContent.trim()"), "DeepSeek Flash高");
  assert.equal(await evaluate("document.querySelector('.step-label').textContent"), "已思考 3 秒");
  // Reading can fail. That is not the same as nothing saved, and opening again retries.
  await evaluate(`window.realFetch=window.fetch; window.fetch=(input,init)=>
    String(input.url||input).endsWith("turn_steps")
      ? Promise.resolve(new Response('"对话存储失败，请重试。"',{headers:{"Content-Type":"application/json","Tauri-Response":"error"}}))
      : realFetch(input,init)`);
  await evaluate("switchChat(null).then(() => switchChat(" + JSON.stringify(chat) + "))");
  await wait("document.querySelectorAll('.message.assistant').length===3");
  await evaluate("document.querySelector('.step-head').click()");
  await wait("document.querySelector('.step-body').textContent.includes('暂时读不到')", "A failed read was not reported");
  await screenshot("read-failed");
  await evaluate("window.fetch=realFetch; document.querySelector('.step-head').click()");
  // This replay never reached the backend, so there is no thinking text to read back.
  await evaluate("document.querySelector('.step-head').click()");
  await wait("document.querySelector('.step-body').textContent.includes('没有保存下来')");
  await evaluate(`setLanguage('en'); document.querySelector(".step[data-state=fail] .step-head").click()`);
  assert.equal(await evaluate("uiError('网络连接失败，请检查网络后重试。')"), "The connection failed. Check your network and try again.");
  assert.equal(await evaluate("document.querySelector('.step-label').textContent"), "Thought for 3s");
  assert.ok(!/[\u4e00-\u9fff]/.test(await evaluate("[...document.querySelectorAll('.steps, #model-pick')].map(e=>e.textContent).join(' ')")), "Untranslated step text");
  await size(760, 570);
  await delay(200);
  await screenshot("history-en");
  await size(1180, 780);

  // The slow-reply note belongs to a live session of this chat with thinking on.
  await evaluate("setLanguage('zh-CN'); live=true; layout()");
  await evaluate("models.slowed('other')");
  await delay(200);
  assert.ok(await evaluate("id('slow-note').hidden"));
  await evaluate("models.slowed(current.id)");
  await wait("!id('slow-note').hidden", "No slow-reply note");
  await screenshot("slow-note");
  await evaluate("[...id('slow-note').querySelectorAll('md-filled-tonal-button')][0].click()");
  await wait("id('slow-note').hidden && models.effort==='none'");
  await evaluate("live=false; layout(); models.paint()");
  console.log("Verified the model picker, thinking and tool steps, their history, the slow-reply note and the low-window home page.");
}
export function handoutPDF(pages) {
  const objects = ["<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [" + pages.map((_, i) => 4 + i * 2 + " 0 R").join(" ") + "] /Count " + pages.length + " >>",
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"];
  for (const [i, text] of pages.entries()) {
    const stream = "BT /F1 18 Tf 40 320 Td (" + text + ") Tj ET";
    objects.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 400] /Resources << /Font << /F1 3 0 R >> >> /Contents " + (5 + i * 2) + " 0 R >>",
      "<< /Length " + stream.length + " >>\nstream\n" + stream + "\nendstream");
  }
  let pdf = "%PDF-1.4\n";
  const offsets = objects.map((body, i) => {
    const at = pdf.length;
    pdf += i + 1 + " 0 obj\n" + body + "\nendobj\n";
    return at;
  });
  const start = pdf.length;
  return pdf + "xref\n0 " + (objects.length + 1) + "\n0000000000 65535 f \n" +
    offsets.map((at) => String(at).padStart(10, "0") + " 00000 n \n").join("") +
    "trailer\n<< /Size " + (objects.length + 1) + " /Root 1 0 R >>\nstartxref\n" + start + "\n%%EOF\n";
}

// Uses the real DeepSeek API and a generated handout.
export async function thinkingChecks(evaluate, until, screenshot) {
  const wait = (expression, label, time = 120000) => until(() => evaluate(expression), time, label || expression);
  await wait("typeof models==='object' && models.model?.id==='deepseek-flash'");
  const ask = async (question) => {
    await evaluate("id('prompt').value=" + JSON.stringify(question) + "; layout(); submitChat()");
    await wait("!pending && current.messages.at(-1).role==='assistant'", "No answer");
    assert.equal(await evaluate("current.messages.at(-1).steps?.some(s=>s.state==='run') ?? false"), false);
    return evaluate("({text:current.messages.at(-1).text,steps:current.messages.at(-1).steps||[]})");
  };
  // A question of its own for each level: the model need not think again about a repeated one.
  for (const [effort, question, answer] of [
    ["none", "17 × 23 等于多少？", /391/],
    ["low", "1 到 100 里能被 3 或 5 整除的整数有多少个？", /47/],
    ["high", "1 到 200 里能被 3 或 7 整除、但不能被 21 整除的整数有多少个？", /76/],
    ["max", "从 1、2、3、4、5、6 里选四个不同的数字组成四位偶数，一共有多少个？", /180/],
  ]) {
    await evaluate("models.save({effort:" + JSON.stringify(effort) + "})");
    const { text, steps } = await ask(question + "直接给出得数。");
    assert.match(text, answer);
    assert.equal(steps.some((s) => s.type === "think"), effort !== "none", effort);
    console.log(effort, JSON.stringify(steps));
  }
  await evaluate("models.save({effort:'low'})");
  const pages = Array.from({ length: 9 }, (_, i) => "Page " + (i + 1) + ". The secret number of this page is " + (3000 + i * 137) + ".");
  await evaluate("importFiles([new File([" + JSON.stringify(handoutPDF(pages)) + "],'handout.pdf',{type:'application/pdf'})])");
  await wait("draftFiles.length===1", "The handout was not added");
  const read = await ask("请用工具看讲义第 8 页，那一页的 secret number 是多少？");
  assert.match(read.text, /3959|3[,，]959/);
  assert.ok(read.steps.some((s) => s.name === "read_pdf" && s.state === "done" && s.args?.pages), JSON.stringify(read.steps));
  console.log("read_pdf", JSON.stringify(read.steps));
  await screenshot("real-pdf");
  const missing = await ask("请用工具读讲义第 40 页，告诉我工具返回了什么。");
  console.log("missing page", JSON.stringify(missing.steps));
  await screenshot("real-missing");

  // Stop while thinking, then reopen the chat: the thinking comes back from the database.
  assert.ok(await evaluate(`(async () => {
    models.save({ effort: "max" });
    id("prompt").value = "证明根号 2 是无理数，并给出三种不同的证明，逐一检查每一步。";
    layout();
    submitChat();
    for (let end = performance.now() + 60000; performance.now() < end; await new Promise((r) => setTimeout(r, 4))) {
      const step = pending?.message?.steps?.[0];
      if (step?.state === "run" && stepView(step).text.length > 20) {
        stopAnswer();
        await historyQueue;
        return true;
      }
    }
  })()`), "No thinking to stop");
  assert.equal(await evaluate("current.messages.at(-1).steps.at(-1).state"), "stop");
  const chat = await evaluate("current.id");
  await delay(1500);
  await evaluate("location.reload()");
  await delay(500);
  await wait("typeof models==='object' && chats.size>0");
  await evaluate("switchChat(" + JSON.stringify(chat) + ")");
  await wait("document.querySelectorAll('.step.think').length>2");
  const texts = await evaluate(`(async () => {
    const out = [];
    for (const message of current.messages) if (message.steps) {
      await loadSteps(message);
      for (const step of message.steps) if (step.type === "think") out.push({ state: step.state, size: step.size, read: stepView(step).text.length });
    }
    return out;
  })()`);
  console.log("read back", JSON.stringify(texts));
  await wait("!id('usage-open').hidden && !id('context-open').hidden", "No saved usage");
  const saved = await evaluate("({total:usage.total,context:usage.context,text:id('usage-open').textContent})");
  console.log("usage", JSON.stringify(saved));
  assert.ok(saved.total.input > 0 && saved.total.output > 0 && saved.context.used > 0);
  assert.equal(saved.context.parts.reduce((n, p) => n + p.tokens, 0), saved.context.used);
  for (const t of texts.filter((t) => t.state === "done")) assert.equal(t.read, t.size);
  await screenshot("real-history");
  // Both boards with what this chat really left behind.
  await evaluate("openBoard('files')");
  await wait("document.querySelector('.file-thumb[data-kind=pdf] img')", "No PDF thumbnail");
  await screenshot("real-files");
  const room = await evaluate("invoke('storage_stats')");
  assert.ok(room.by_kind.pdf > 0 && room.used >= room.by_kind.pdf && room.state === "ok", JSON.stringify(room));
  assert.ok(await evaluate("!!id('space-meter').querySelector('button')"));
  // Little is stored, so nothing has to go. A list is accepted once.
  const twice = await evaluate(`(async () => {
    const plan = await invoke("storage_plan", { limit: 2e9 }), first = await invoke("storage_clean", { token: plan.token });
    return { plan, first, again: await invoke("storage_clean", { token: plan.token }).catch((err) => err.code) };
  })()`);
  assert.deepEqual([twice.plan.enough, twice.plan.bytes, twice.first.count, twice.again], [true, 0, 0, "plan_expired"]);
  await evaluate("openBoard(null); models.save({effort:'none'})");
  const noted = await ask("请记住：我喜欢先看图，再看公式。");
  console.log("remember", JSON.stringify(noted));
  await evaluate("openBoard('memory')");
  await wait("document.querySelector('.memory .link')", "The memory or its source is missing");
  await delay(900);
  await screenshot("real-memory");
  const counted = await evaluate("invoke('memory_stats')");
  console.log("memory", JSON.stringify(counted), JSON.stringify(await evaluate("invoke('memory_model_state')")));
  assert.ok(counted.items > 0 && counted.growth.length === 30 && counted.growth.at(-1) === counted.items);
  for (const [format, name] of [["json", /^StudyPal-memory-.+\.json$/], ["markdown", /^StudyPal-memory-.+\.md$/]])
    assert.match(await evaluate("invoke('memory_save', { format: " + JSON.stringify(format) + " })"), name);
  await evaluate("document.querySelector('.memory .link').click()");
  await wait("board===null && current.id===" + JSON.stringify(chat));
  console.log("Real DeepSeek: four thinking levels, read_pdf, a missing page, stopping, reading the thinking back, and both boards passed.");
}
