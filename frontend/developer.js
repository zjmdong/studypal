"use strict";

(() => {
  const dialog = id("developer-panel"), entry = id("developer-entry");
  let enabled = false, unsubscribe, generation = 0, request = 0, selected;
  let rows = [], transitions = Promise.resolve();

  function el(tag, text, css) {
    const node = document.createElement(tag);
    if (text != null) node.textContent = text;
    if (css) node.className = css;
    return node;
  }

  function metric(name, value) {
    const cell = el("div");
    cell.append(el("dt", tr(name)), el("dd", value ?? "—"));
    return cell;
  }

  function section(title, values, display, open = false) {
    const block = el("details"), heading = el("summary", tr(title));
    block.open = open;
    block.append(heading);
    if (!values.length) block.append(el("p", tr("无记录"), "dev-muted"));
    else for (const value of values) block.append(display(value));
    return block;
  }

  function ledgerTable(ledger) {
    const names = ["稳定前缀", "项目与档案", "召回", "检查点", "最近回合", "场景", "本轮输入"];
    const table = el("table"), head = table.createTHead().insertRow();
    for (const label of ["上下文块", "Token", "条目"]) head.append(el("th", tr(label)));
    const body = table.createTBody();
    ledger.blocks.forEach((block, i) => {
      const row = body.insertRow();
      row.insertCell().textContent = tr(names[i]);
      row.insertCell().textContent = block.tokens;
      row.insertCell().textContent = block.entries.join(", ") || "—";
    });
    return table;
  }

  function jsonBlock(value) { return el("pre", JSON.stringify(value, null, 2)); }
  function render() {
    const list = id("dev-list"), detail = id("dev-detail");
    list.replaceChildren(); detail.replaceChildren();
    const current = rows.find(r => r.turn_id === selected) || rows[0];
    if (!current) { detail.append(el("p", tr("暂无回合记录"), "dev-muted")); return; }
    selected = current.turn_id;
    for (const record of rows) {
      const item = el("button");
      item.type = "button";
      item.setAttribute("aria-current", String(record === current));
      item.append(el("strong", record.capability), el("small", record.model), el("code", record.turn_id.slice(-8)));
      item.onclick = () => { selected = record.turn_id; render(); list.querySelector('[aria-current="true"]').focus(); };
      list.append(item);
    }
    const heading = el("div", null, "dev-record-head");
    const title = el("div");
    title.append(el("h3", current.capability), el("span", current.model, "dev-muted"));
    const save = el("button", tr("导出本轮"));
    save.id = "dev-export";
    save.onclick = async () => {
      try { const path = await invoke("export_developer_turn", {turnId: current.turn_id}); toast(tr("已导出到 {path}", {path})); }
      catch (err) {toast(uiError(err));}
    };
    heading.append(title, save);
    const stats = el("dl", null, "dev-metrics"), latency = n => n == null ? "—" : n + " ms";
    stats.append(metric("首字",latency(current.first_ms)), metric("总耗时",latency(current.total_ms)),
      metric("输入 / 缓存 / 输出",current.usage ? [current.usage.input,current.usage.cached,current.usage.output].join(" / ") : "—"));
    const state = {completed:"已完成", cancelled:"已取消", failed:"失败"};
    const meta = el("p", tr(state[current.status] || "进行中") + " · " + current.turn_id, "dev-meta");
    detail.append(heading, meta, stats, section("上下文账本",current.ledgers,ledgerTable,true),
      section("已发送的消息",current.requests,jsonBlock), section("工具调用和结果",current.tools,jsonBlock),
      section("压缩记录",current.compactions,jsonBlock), section("错误",current.errors,jsonBlock));
  }

  async function refresh() {
    if (!enabled || !dialog.open) return;
    const ticket = ++request;
    const result = await invoke("developer_turns");
    if (ticket === request && enabled && dialog.open) {rows = result; render();}
  }

  async function setMode(value) {
    const debug = await invoke("set_developer_mode", {enabled:value});
    enabled = value;
    storeLocal("developerMode", value);
    entry.hidden = !value;
    id("dev-demo").hidden = !debug;
    if (unsubscribe) {unsubscribe(); unsubscribe = null;}
    if (value) {
      unsubscribe = await listen("developer-turn", () => refresh().catch(err => toast(uiError(err))));
    } else if (dialog.open) { dialog.close(); }
  }

  entry.onclick = () => { dialog.showModal(); refresh().catch(err => toast(uiError(err))); };
  id("dev-close").onclick = () => dialog.close();
  dialog.onclose = () => {
    ++request; ++generation; rows = []; selected = null;
    id("dev-list").replaceChildren(); id("dev-detail").replaceChildren();
    if (enabled) entry.focus();
  };
  id("dev-demo").onclick = async () => {
    const button = id("dev-demo"), active = generation;
    button.disabled = true;
    try { await invoke("developer_demo"); }
    catch (err) { if (enabled && active === generation) toast(uiError(err)); }
    finally { button.disabled = false; }
  };
  addEventListener("studypal-language", () => {if (dialog.open) render();});
  addEventListener("keydown", e => {
    const modifier = /Mac/i.test(navigator.platform) ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
    if (!modifier || !e.shiftKey || e.altKey || e.code !== "KeyD" || e.repeat) return;
    e.preventDefault(); e.stopImmediatePropagation();
    transitions = transitions.then(() => setMode(!enabled)).catch(err => toast(uiError(err)));
  }, true);
  transitions = setMode(loadLocal("developerMode", false) === true).catch(err => toast(uiError(err)));
})();
