import assert from "node:assert/strict";

// A fresh WebView and isolated debug database. No model, microphone or credentials.
export async function historyChecks(evaluate, until) {
  await evaluate("historyQueue.then(() => true)");
  const metrics = await evaluate(`(async () => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 128;
    const ctx = canvas.getContext("2d"), pixels = ctx.createImageData(128,128);
    let noise = 17;
    for (let i=0; i<pixels.data.length; i+=4) {
      noise = (Math.imul(noise,1664525)+1013904223) >>> 0;
      pixels.data.set([noise & 255, noise >>> 8 & 255, noise >>> 16 & 255, 255], i);
    }
    ctx.putImageData(pixels,0,0);
    const png = canvas.toDataURL("image/png"), webp = canvas.toDataURL("image/webp");
    const files = [];
    const archived = Array.from({length:500}, (_,i) => ({
      id:"legacy-"+i, title:"Chat "+i, updated:1700000000000+i, messages:[]
    }));
    function question(c,n,withImage) {
      const msg = {role:"user",text:"Question "+n};
      if (withImage) {
        const key="file-"+files.length, name="sheet-"+n+".png";
        files.push({id:key,chat:c.id,name,text:"line 1\\r\\nline 2",images:[files.length%2?webp:png]});
        msg.attachments=[{id:key,name}];
      }
      c.messages.push(msg,{role:"event",text:"event"},{role:"assistant",text:"Answer "+n,timing:{total:42}});
    }
    for(let n=0;n<11;n++) question(archived[0],n,n===5 || n===9);
    archived[0].messages.push({role:"user",text:"unanswered"});
    for(let i=1;i<499;i++) question(archived[i],i,i<=198);
    await fileTransaction("readwrite", store => {for(const file of files) store.put(file)});
    const key="studypal.desktop.history", marker=key+".sqlite";
    localStorage.setItem(key,JSON.stringify([...archived,null]));
    const old=JSON.parse(localStorage.getItem(key))[0];
    const originalLoader=loadFile;
    let expected;
    try {
      current=old;
      loadFile=id=>fileTransaction("readonly",store=>store.get(id));
      expected=await pairs();
    } finally {loadFile=originalLoader;current=makeChat();}
    localStorage.removeItem(marker);
    let frames=0, gap=0, last=performance.now(), watching=true;
    function frame(now) {
      gap=Math.max(gap,now-last);last=now;frames++;
      if(watching) requestAnimationFrame(frame);
    }
    await new Promise(resolve=>requestAnimationFrame(()=>{last=performance.now();requestAnimationFrame(frame);resolve()}));
    const start=performance.now();
    await importHistory();
    const elapsed=performance.now()-start;
    await new Promise(resolve=>requestAnimationFrame(resolve));
    watching=false;
    await refreshHistory();
    await switchChat(old.id);
    if(JSON.stringify(current.messages)!==JSON.stringify(old.messages)) {
      // JSON object member order is immaterial; compare all fields recursively.
      const stable = v => v && typeof v==="object" ? Array.isArray(v)?v.map(stable):
        Object.fromEntries(Object.keys(v).sort().map(k=>[k,stable(v[k])])) : v;
      if(JSON.stringify(stable(current.messages))!==JSON.stringify(stable(old.messages))) throw Error("display messages changed");
    }
    const actual=await pairs();
    if(JSON.stringify(actual)!==JSON.stringify(expected)) throw Error("history sent to the model differs");
    if(actual.length!==8 || actual.filter(p=>p.length===3).length!==1 || actual.at(-2)[2][0].images[0]!==webp)
      throw Error("recent pairs or MIME changed");
    for(const f of files.slice(0,2)) {
      const saved=await loadFile(f.id);
      if(saved.images[0]!==f.images[0] || saved.text!==f.text || saved.name!==f.name) throw Error("attachment changed");
    }
    const legacy=await fileTransaction("readonly",s=>s.get(files[0].id));
    if(!localStorage.getItem(marker) || !localStorage.getItem(key) || legacy.images[0]!==png) throw Error("rollback archive changed");
    return {conversations:storedChats().length,images:files.length,encodedMiB:+(files.reduce((s,f)=>s+f.images[0].length,0)/1048576).toFixed(2),
      elapsedMs:Math.round(elapsed),frames,maxFrameGapMs:Math.round(gap)};
  })()`);
  assert.equal(metrics.conversations,500);
  assert.equal(metrics.images,200);
  assert(metrics.frames>0);
  console.log("Legacy import in WebView2",metrics);

  const newFile = await evaluate(`(async()=>{
    await switchChat(null);
    const chat=current.id, file={id:makeId(),name:"notes.txt",text:"synthetic text",images:[]};
    addUser("New question",[file]);
    answerEvent("answer",{text:"New answer",ms:10});
    finishTurn();
    await historyQueue;
    if(fileMemory.has(file.id)) throw Error("file still in write cache");
    await switchChat(null);
    await switchChat(chat);
    const result=await pairs();
    await deleteChat(chat);
    await switchChat("legacy-0");
    return result;
  })()`);
  assert.deepEqual(newFile,[["New question","New answer",[{name:"notes.txt",text:"synthetic text",images:[]}] ]]);

  // Subscribe as a peer window. Mutations use the real Tauri commands and emitted
  // events, including the normal source-window filter in the app's listener.
  await evaluate(`(async()=>{
    window.stopPeer=await listen("conversation-changed",e=>conversationChanged({payload:{...e.payload,source:"peer-window"}}));
    await invoke("rename_conversation",{id:current.id,title:"Renamed",updated:Date.now()});
  })()`);
  await until(()=>evaluate('current.title==="Renamed" && current.named'),5000,"peer rename did not refresh");
  await evaluate(`invoke("save_conversation",{data:{id:current.id,title:"stale title",updated:Date.now(),
    create:false,changes:[{id:"peer-msg",anchor:"peer-msg",message:{role:"user",text:"Peer question"}}]}})`);
  await until(()=>evaluate('current.messages.at(-1).text==="Peer question" && current.title==="Renamed"'),5000,"peer append did not refresh");
  await evaluate('invoke("delete_conversation",{id:current.id})');
  await until(()=>evaluate('!current.messages.length && storedChats().length===499'),5000,"peer delete did not refresh");
  await evaluate("stopPeer(); localStorage.removeItem('studypal.desktop.history.sqlite'); location.reload()");
  await until(()=>evaluate("typeof storedChats==='function' && storedChats().length===499"),30000,"deleted chat was imported again");
  assert.equal(await evaluate("storedChats().some(c=>c.id==='legacy-0')"),false);
}
