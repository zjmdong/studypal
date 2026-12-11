import assert from "node:assert/strict";

// Uses the smoke runner's isolated WebView profile. Never return a key from the WebView.
export async function settingsChecks(evaluate, until, cdp) {
  const wait = (expression) => until(() => evaluate(expression), 12000, expression);
  const ready = "Boolean(document.getElementById('profile')?.onclick)";
  const open = async () => {
    await evaluate("settings.open()");
    await wait("id('settings').open && !settings.controls.camera.hasAttribute('aria-busy')");
  };
  const labels = () => evaluate(`['camera','microphone','configName'].map(k => {
    const s=settings.controls[k]; const o=s.options.find(o=>o.value===s.value);
    return [s.displayText,s.shadowRoot.querySelector('.display-text')?.textContent.trim() || s.shadowRoot.querySelector('#label')?.textContent.trim(),o?.textContent.trim()];
  })`);
  const visible = async () => {
    for(const [display, rendered, expected] of await labels()) {
      assert.ok(expected);
      assert.equal(display, expected);
      assert.equal(rendered, expected);
    }
  };
  await evaluate("localStorage.clear();location.reload()");
  await wait(ready);
  await open();
  await visible();
  await evaluate("settings.tab('updates')");
  assert.ok(await evaluate("!document.querySelector('[data-page=updates]').hidden && settings.controls.updateAutomatic.selected && settings.controls.updateSource.value==='auto'"));
  assert.equal(await evaluate("id('update-version').textContent"), await evaluate("window.__TAURI__.app.getVersion()"));
  assert.ok(await evaluate("id('check-update').matches(':defined') && !!id('check-update').shadowRoot"));
  await evaluate("id('close-settings').click()");
  await wait("!id('settings').open");
  await evaluate("deviceList={camera:['stale camera for test'],microphone:[]}");
  await open();
  await wait("!deviceList.camera.includes('stale camera for test') && !settings.controls.camera.options.some(o=>o.value==='stale camera for test')");
  const version = await evaluate("window.__TAURI__.app.getVersion()");
  await wait("id('app-version').textContent");
  assert.equal(await evaluate("id('app-version').parentElement.textContent.trim()"), "Windows 桌面版 " + version);
  await evaluate("settings.controls.language.value='en';settings.controls.language.onchange()");
  await visible();
  assert.equal(await evaluate("id('app-version').parentElement.textContent.trim()"), "Windows desktop " + version);
  // About lists the version and the GitHub link.
  assert.ok(await evaluate("!id('refresh-devices') && !id('devices-note') && document.querySelectorAll('[data-page=about] .facts > div').length===2 && !!document.querySelector('[data-page=about] .facts a[href=\"https://github.com/zjmdong/studypal\"]')"));
  await evaluate("settings.populateDevices()");
  await visible();
  await evaluate("for(const k of ['camera','microphone']) {const s=settings.controls[k]; if(s.options.length>1)s.value=s.options[1].value}");
  const devices = await evaluate("['camera','microphone'].map(k=>settings.controls[k].value)");
  await evaluate("settings.tab('updates'); settings.controls.updateAutomatic.selected=false; settings.controls.updateSource.value='cloudflare'");
  await evaluate("settings.configs.push({name:'Regression profile',prompt:'Test'});settings.fillConfigs('Regression profile');settings.showConfig()");
  await evaluate("settings.save()");
  await wait("id('settings').open && id('save-note').textContent===tr('设置已保存')");
  await evaluate("settings.tab('chat'); id('config-prompt').value='Second save'; id('config-prompt').oninput(); settings.save()");
  await wait("id('settings').open && settings.section==='chat' && settings.current.configs.at(-1).prompt==='Second save'");
  await evaluate("id('config-prompt').value='Unsaved'; id('config-prompt').oninput()");
  assert.equal(await evaluate("settings.current.configs.at(-1).prompt"), "Second save");
  await evaluate("id('close-settings').click()");
  await evaluate("location.reload()");
  await wait(ready);
  await open();
  await visible();
  assert.deepEqual(await evaluate("['camera','microphone'].map(k=>settings.controls[k].value)"), devices);
  assert.equal(await evaluate("settings.controls.configName.displayText"),"Regression profile");
  await evaluate("settings.tab('updates')");
  assert.ok(await evaluate("!settings.controls.updateAutomatic.selected && settings.controls.updateSource.displayText==='Cloudflare'"));
  assert.deepEqual(await evaluate("invoke('get_update_settings')"), {automatic:false, source:"cloudflare", skipped:null});
  await evaluate("settings.tab('api')");
  assert.equal(await evaluate("id('api-key').querySelectorAll('[slot=trailing-icon]').length"), 1);
  await wait("id('api-key').value.startsWith('•')");
  await evaluate("id('reveal-key').click()");
  await wait("id('api-key').type==='text' && id('api-key').value.length>8 && !id('api-key').value.includes('•')");
  await evaluate("id('reveal-key').click()");
  await wait("id('api-key').type==='password' && id('api-key').value.startsWith('•')");
  const url = "https://studypal-regression.invalid";
  try {
    await evaluate(`id('api-url').value='${url}'; id('api-url').oninput(); id('api-model').value='fixture'; id('api-key').focus()`);
    await cdp("Input.insertText", { text: "fixture-only" });
    await wait("id('api-key').value==='fixture-only'");
    const {result: input} = await cdp("Runtime.evaluate", { expression: "id('api-key').shadowRoot.querySelector('input')" });
    const {node} = await cdp("DOM.describeNode", { objectId: input.objectId, depth: -1, pierce: true });
    const visit = n => [n, ...(n.children || []).flatMap(visit), ...(n.shadowRoots || []).flatMap(visit)];
    for (const reveal of visit(node).filter(n => n.attributes?.some(a=>a.includes("reveal")))) {
      const box = await cdp("DOM.getBoxModel", {backendNodeId: reveal.backendNodeId}).catch(()=>null);
      assert.ok(!box?.model.width || !box.model.height, "The WebView password reveal still occupies space");
    }
    assert.ok(await evaluate("id('reveal-key').getBoundingClientRect().width>0"));
    await evaluate("settings.save()");
    await wait("id('settings').open && id('save-note').textContent===tr('设置已保存')");
    await evaluate("id('cancel-settings').click()");
    await evaluate("location.reload()");
    await wait(ready);
    await open();
    await wait("id('api-key').value.startsWith('•')");
    await evaluate("id('reveal-key').click()");
    assert.ok(await wait("id('api-key').value==='fixture-only'"));
    await evaluate("id('api-service').value='asr';id('api-service').onchange();id('api-url').value='https://studypal-regression.invalid';id('api-url').oninput()");
    assert.equal(await evaluate("invoke('project_key',{service:'asr',url:'https://studypal-regression.invalid',reveal:false}).then(key => key.length)"), 0);
  } finally {
    await evaluate(`invoke('save_service_key',{service:'chat',url:'${url}',key:''})`);
  }
  console.log("Settings labels, translation, saved choices, masked/revealed keys and service isolation passed.");
}
