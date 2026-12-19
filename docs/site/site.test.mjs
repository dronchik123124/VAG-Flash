import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join, posix } from 'node:path';

const site = 'target/site';
const read = (path) => readFileSync(join(site, path), 'utf8');
const catalog = JSON.parse(readFileSync('target/site-input/catalog.json', 'utf8'));
const files = readdirSync(site, { recursive: true });
const pages = files.filter((name) => name.endsWith('.html'));

test('all relative links, fragments and assets work under the repository prefix', () => {
  assert.equal(pages.length, 5 + catalog.procedures.length * 2);
  for (const page of pages) {
    const html = read(page);
    assert.doesNotMatch(
      html,
      /<script|<iframe|<form|[\u2013\u2014]|\{\w+\}|undefined|\/Users\/|\/private\/tmp\//i
    );
    for (const [, attr, url] of html.matchAll(/(href|src)="([^"]*)"/g)) {
      if (/^https?:/.test(url)) {
        assert.equal(attr, 'href');
        continue;
      }
      assert.doesNotMatch(url, /^\/|:/);
      const [path, hash] = url.split('#');
      const dest = path ? posix.join(posix.dirname(page.replaceAll('\\', '/')), path) : page;
      const file = dest.endsWith('/') ? dest + 'index.html' : dest;
      assert.ok(!file.startsWith('..') && existsSync(join(site, file)), page + ' -> ' + url);
      if (hash) assert.ok(read(file).includes(`id="${hash}"`), page + ' -> ' + url);
    }
  }
});

for (const lang of ['en', 'uk']) {
  test(lang + ' guide index and QR destinations agree with the catalog', () => {
    const index = read(lang + '/index.html');
    for (const p of catalog.procedures) {
      assert.ok(index.includes(`href="${p.id}/"`));
      const html = read(`${lang}/${p.id}/index.html`);
      assert.ok(html.includes(`<html lang="${lang}"`));
      assert.ok(
        html.includes(
          `hreflang="${lang === 'en' ? 'uk' : 'en'}" href="../../../${lang === 'en' ? 'uk' : 'en'}/${p.id}/"`
        )
      );
      assert.ok(html.includes(p.title[lang].replaceAll('&', '&amp;')));
      assert.ok(html.includes(p.checked));
      for (const key of ['if_it_fails', 'after_update']) {
        if (p[key]) assert.ok(html.includes(`id="${key}"`));
        if (p[key]?.procedure) assert.ok(html.includes(`href="../../${p[key].procedure}/"`));
      }
      for (const step of p.steps) {
        for (const url of step.sources)
          assert.ok(html.includes(`href="${url.replaceAll('&', '&amp;')}"`));
        for (const pattern of step.when?.trains ?? []) assert.ok(html.includes(pattern));
      }
    }
  });
  test(
    lang + ' prerequisites, conditions, expert restrictions and examples survive rendering',
    () => {
      const guide = (id) => read(lang + '/' + id + '/index.html');
      const toolbox = guide('toolbox/olli991-install');
      assert.ok(toolbox.includes('id="developer-mode-5f"'));
      assert.ok(toolbox.indexOf('id="developer-mode-5f"') < toolbox.indexOf('id="steps"'));
      assert.match(guide('firmware/mst2-update'), /class="condition"/);
      assert.match(guide('activation/congo'), /class="badge"/);
      assert.match(guide('region-conversion/mhi2'), /class="badge"/);
      assert.match(guide('firmware/mhi2-update'), /=&gt;M.I.B.&lt;=/);
      assert.match(guide('app'), /MST2_EU_SK_ZR_P0478T/);
      assert.match(guide('app'), /screens\/chat.webp/);
    }
  );
}
