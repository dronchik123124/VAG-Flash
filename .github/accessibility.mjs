import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const axe = readFileSync('app/ui/node_modules/axe-core/axe.min.js', 'utf8');
const base = 'http://127.0.0.1:4444';
async function request(path, body, method = 'POST') {
  const res = await fetch(base + path, {
    method, headers: {'Content-Type':'application/json'}, body: JSON.stringify(body),
    signal: AbortSignal.timeout(60000)
  });
  const {value} = await res.json();
  if (!res.ok || value?.error) throw Error(value?.message || res.statusText);
  return value;
}

const {sessionId} = await request('/session', {
  capabilities: {alwaysMatch: {'tauri:options': {application:resolve('target/debug/vagflash-app.exe')}}}
});
const session = '/session/' + sessionId;
const run = (script,...args) => request(session + '/execute/sync',{script,args});
async function until(script,...args) {
  for(let i=0;i<100;i++) {
    if (await run(script,...args)) return;
    await delay(150);
  }
  throw Error('Page not ready: ' + args.join(' '));
}
try {
  await until("return document.querySelectorAll('nav a').length === 7");
  await run(axe);
  const failures = [];
  for(const page of ['garage','prepare','library','drives','guides','assistant','settings']) {
    await run("document.querySelector('nav a[href$=\"/'+arguments[0]+'\"]').click()",page);
    await until("return location.pathname.endsWith('/'+arguments[0]) && !!document.querySelector('main h1')",page);
    if (page==='guides') await until("return !!document.querySelector('main article')");
    const result = await request(session + '/execute/async',{
      script:`const done=arguments[arguments.length-1];
        window.axe.run(document,{runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa']}})
        .then(r=>done(r.violations.map(v=>({id:v.id,nodes:v.nodes.map(n=>n.target)}))))
        .catch(e=>done({error:'axe',message:String(e)}))`,
      args:[]
    });
    if (result.length) failures.push({page,violations:result});
  }
  if (failures.length) throw Error(JSON.stringify(failures,null,2));
} finally {
  await request(session,undefined,'DELETE');
}
