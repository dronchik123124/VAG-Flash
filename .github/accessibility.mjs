import { readFileSync } from 'node:fs';
import { setTimeout as delay } from 'node:timers/promises';

const axe = readFileSync('app/ui/node_modules/axe-core/axe.min.js', 'utf8');
const pages = [
  'start',
  'garage',
  'prepare',
  'library',
  'drives',
  'skins',
  'guides',
  'assistant',
  'settings'
];

async function request(path, body, method = 'POST') {
  try {
    const res = await fetch('http://127.0.0.1:4444' + path, {
      method,
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(60000)
    });
    const { value } = await res.json();
    if (!res.ok || value?.error) throw Error(value?.message || res.statusText);
    return value;
  } catch (cause) {
    throw Error(`${method} ${path} failed`, { cause });
  }
}

console.log('Attaching tauri-driver to the running WebView2');
const { sessionId } = await request('/session', {
  capabilities: {
    alwaysMatch: {
      browserName: 'webview2',
      'ms:edgeOptions': { debuggerAddress: '127.0.0.1:9222' }
    }
  }
});
const session = '/session/' + sessionId;
const run = (script, ...args) => request(session + '/execute/sync', { script, args });

async function until(script, ...args) {
  for (let i = 0; i < 100; i++) {
    if (await run(script, ...args)) return;
    await delay(150);
  }
  throw Error('Page not ready: ' + script + ' ' + args.join(' '));
}

async function press(value) {
  const actions = [{ type: 'keyDown', value }, { type: 'keyUp', value }];
  await request(session + '/actions', { actions: [{ type: 'key', id: 'keyboard', actions }] });
}

const failures = [];
async function audit(page) {
  console.log('Running axe on ' + page);
  const violations = await request(session + '/execute/async', {
    script: `const done = arguments[arguments.length - 1];
      document.fonts.ready.then(() => window.axe.run(document, {
        runOnly: {type: 'tag', values: ['wcag2a','wcag2aa','wcag21a','wcag21aa']}
      })).then(r => done(r.violations.map(v => ({
        id: v.id, nodes: v.nodes.map(n => ({target: n.target, reason: n.failureSummary}))
      })))).catch(e => done({error: 'axe', message: String(e)}));`,
    args: []
  });
  if (!Array.isArray(violations)) throw Error('Missing axe results for ' + page);
  if (violations.length) failures.push({ page, violations });
}

try {
  await until("return document.querySelectorAll('nav a').length === arguments[0]", pages.length);
  await run(axe);
  for (const page of pages) {
    console.log('Opening ' + page + ' by keyboard');
    await run(`document.querySelector('nav a[href$="/'+arguments[0]+'"]').focus()`, page);
    await press('\uE007'); // Enter
    await until(
      `return location.pathname.endsWith('/' + arguments[0])
        && document.querySelector('main h1')?.textContent === document.querySelector('nav [aria-current]')?.textContent.trim()`,
      page
    );
    if (page === 'guides') await until("return !!document.querySelector('main li button')");
    await audit(page);
    if (page === 'garage') {
      // The first button in the page header opens the assistant.
      await run("[...document.querySelectorAll('main button')].at(-1).focus()");
      await press('\uE007');
      await until("return location.pathname.endsWith('/garage/new') && !!document.querySelector('main input')");
      await audit('garage/new');
    }
  }
  if (failures.length) throw Error(JSON.stringify(failures, null, 2));
  console.log('All desktop accessibility checks passed');
} finally {
  await request(session, undefined, 'DELETE');
}
