import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";

// Usage, context and the summary line, from replayed backend events on an isolated profile.
export async function usageChecks(evaluate, until, cdp, screenshot) {
  const wait = (expression, label) => until(() => evaluate(expression), 12000, label || expression);
  const text = (id) => evaluate(`id(${JSON.stringify(id)}).textContent`);
  const size = (width, height) =>
    cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  const context = (history, summary = 0) => JSON.stringify({
    used: history + summary + 8600, limit: 256000, window: 1000000, compact_at: 179200,
    parts: [["system", 5400], ["tools", 1300], ["memory", 1900], ["summary", summary], ["history", history], ["scene", 0], ["input", 0]]
      .map(([key, tokens]) => ({ key, tokens })),
  });
  const inside = (id) => evaluate(`(() => { const r=id(${JSON.stringify(id)}).getBoundingClientRect(); return r.left>=0 && r.top>=0 && r.right<=innerWidth && r.bottom<=innerHeight; })()`);
  await evaluate("localStorage.clear();location.reload()");
  await delay(500);
  await wait("typeof usage==='object' && !!models.model && !!id('profile').onclick");
  await size(1180, 780);
  assert.ok(await evaluate("id('meter').hidden"), "A new chat has nothing to show");

  // Two requests of one turn add up, and the price only when every request has one.
  await evaluate(`addUser("第一问",[]);
    const row = (turn_id,input,cache_hit,output,reasoning,amount) => answerEvent("usage",{turn_id,input,cache_hit,output,reasoning,cost:{amount,currency:"CNY"}});
    window.row = row;
    row("t1",50000,40000,900,700,0.0144); row("t1",20300,12000,200,0,0.0089);
    answerEvent("context",{conversation_id:current.id,...${context(71200)}});
    answerEvent("answer",{text:"好的。",ms:5})`);
  assert.equal(await text("usage-open"), "7.1 万 token · 约 ¥0.02");
  assert.equal(await evaluate("Math.round(parseFloat(usage.fill.style.width))"), 31);
  assert.equal(await evaluate("id('context-open').title"), "上下文已用 31%");
  await evaluate("id('usage-open').click()");
  await wait("id('usage-panel').matches(':popover-open')");
  assert.match(await text("usage-panel"), /小派读的7 万7 万/);
  await screenshot("usage");
  await evaluate("id('usage-panel').hidePopover(); id('context-open').click()");
  await wait("id('context-panel').matches(':popover-open')");
  assert.ok(await inside("context-panel"));
  const panel = await text("context-panel");
  assert.match(panel, /已用 31\.2%8 万 \/ 25\.6 万/);
  assert.match(panel, /剩余空间17\.6 万68\.8%/);
  assert.match(panel, /70% 自动整理/);
  assert.ok(!panel.includes("当前纸面"), "Empty parts are not listed");
  await screenshot("context");
  await evaluate("id('context-panel').hidePopover()");
  assert.equal(await evaluate("moneyText({amount:0.004,currency:'CNY'},true)"), "不到 ¥0.01");

  // The turn's own numbers stay until the saved total arrives.
  await evaluate("finishTurn(); historyQueue.then(() => true)");
  await delay(300);
  assert.equal(await text("usage-open"), "7.1 万 token · 约 ¥0.02");

  // Past the threshold the capsule turns orange; the line in the chat says what happens.
  await evaluate(`addUser("第二问",[]); answerEvent("answer",{text:"继续。",ms:5});
    answerEvent("context",{conversation_id:current.id,...${context(174300)}}); finishTurn(); historyQueue.then(() => true)`);
  await evaluate("usage.compaction({conversation_id:current.id,id:'c1',state:'started',kind:'summary',trigger:'background',turns:18,before:182900})");
  assert.ok(await evaluate("id('context-open').classList.contains('high')"));
  assert.equal(await evaluate("document.querySelector('.compact').dataset.state"), "run");
  await delay(400);
  await screenshot("compacting");
  await evaluate("usage.compaction({conversation_id:'another chat',id:'c9',state:'started'})");
  assert.equal(await evaluate("document.querySelectorAll('.compact').length"), 1);
  await evaluate(`usage.compaction({conversation_id:current.id,id:'c1',state:'finished',turns:18,before:182900,after:59800,ms:3200});
    usage.setContext({conversation_id:current.id,...${context(46000, 5200)}}); document.querySelector(".compact-head").click()`);
  assert.equal(await evaluate("document.querySelectorAll('.compact').length"), 1);
  assert.match(await evaluate("document.querySelector('.compact .step-body').textContent"), /较早的 18 轮.*71\.4% → 23\.4%.*3\.2 秒/);
  assert.ok(await evaluate("!id('context-open').classList.contains('high')"));
  await screenshot("compacted");
  // It stays after the turn it followed.
  await evaluate("addUser('第三问',[]); answerEvent('answer',{text:'好。',ms:5}); finishTurn()");
  assert.deepEqual(await evaluate("[...id('messages').children].map(n=>n.className.split(' ').slice(0,2).join(' '))"),
    ["message user", "message assistant", "message user", "message assistant", "compact", "message user", "message assistant"]);
  await evaluate("usage.compaction({conversation_id:current.id,id:'c2',state:'failed',turns:3,before:180000,ms:900})");
  assert.match(await evaluate("[...document.querySelectorAll('.compact')].at(-1).textContent"), /没有整理成功.*对话不受影响/);

  // A request that was too long goes without older turns once. Nothing was summarized.
  await evaluate("usage.compaction({conversation_id:current.id,id:'c3',state:'started',kind:'omitted',trigger:'emergency',turns:4,before:262000})");
  assert.match(await evaluate("[...document.querySelectorAll('.compact')].at(-1).textContent"), /正在略过较早的几轮.*略过了较早的 4 轮/);
  await evaluate("usage.compaction({conversation_id:current.id,id:'c3',state:'finished',kind:'omitted',trigger:'emergency',turns:4,before:262000,after:150000,ms:40}); [...document.querySelectorAll('.compact-head')].at(-1).click()");
  const omitted = await evaluate("[...document.querySelectorAll('.compact')].at(-1).textContent");
  assert.match(omitted, /这次回答略过了较早的几轮.*没有写摘要/);
  assert.ok(!omitted.includes("变成了摘要"), omitted);
  await screenshot("omitted");
  // Summarizing before a question is sent goes above that question.
  await evaluate("addUser('第四问',[]); usage.compaction({conversation_id:current.id,id:'c4',state:'started',kind:'summary',trigger:'before_send',turns:2,before:240000})");
  assert.equal(await evaluate("id('messages').querySelectorAll('.message.user')[3].previousElementSibling.dataset.state"), "run");
  await evaluate("usage.compaction({conversation_id:current.id,id:'c4',state:'finished',after:90000,ms:900}); answerEvent('answer',{text:'好。',ms:5}); finishTurn()");

  // A service that reports nothing says so instead of showing zero.
  await evaluate("historyQueue.then(() => true)");
  await wait("id('usage-open').textContent==='未提供用量'");
  await evaluate("id('usage-open').click()");
  assert.match(await text("usage-panel"), /此服务未提供用量/);
  await evaluate("id('usage-panel').hidePopover()");

  await evaluate("setLanguage('en'); usage.load(true).then(() => true)");
  await size(760, 570);
  await evaluate(`usage.total={input:1240000,cache_hit:900000,output:52000,reasoning:31000,cost:{amount:0.213,currency:"USD"}}; usage.paint(); id("context-open").click()`);
  assert.equal(await text("usage-open"), "1.3M tokens · about $0.213");
  await delay(200);
  assert.ok(await inside("context-panel"));
  assert.ok(!/[\u4e00-\u9fff]/.test(await text("context-panel")));
  await screenshot("context-en");
  await evaluate("id('context-panel').hidePopover(); id('usage-open').click()");
  assert.ok(!/[\u4e00-\u9fff]/.test(await text("usage-panel")));
  await screenshot("usage-en");
  // A late background update can overlap a streaming or already saved answer.
  await evaluate(`usage.turn={id:"running",input:10,output:2};
    usage.running=true;
    usage.total={input:120,output:6,answer:{input:100,output:3},background:{input:20,output:3}};
    usage.paint()`);
  assert.equal(await evaluate("usage.all.input"), 130);
  assert.match(await text("usage-panel"), /Q&A.*Summaries and memory/);
  await evaluate('usage.total.last_turn_id="running"; usage.paint()');
  assert.equal(await evaluate("usage.all.input"), 120);
  // Switching chats clears both at once.
  await evaluate("switchChat(null)");
  await wait("id('meter').hidden && !document.querySelector('.compact') && !id('usage-panel').matches(':popover-open')");
  console.log("Verified usage, price, context parts, the capsule and the summary line.");
}