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
      assert.match(guide('app'), /screens\/assistant.webp/);
    }
  );
}

const wiki = 'target/wiki';
const wikiPages = readdirSync(wiki);
const markdown = (file) => readFileSync(join(wiki, file + '.md'), 'utf8');
const wikiUrl = 'https://github.com/dronchik123124/VAG-Flash/wiki';
const siteUrl = 'https://dronchik123124.github.io/VAG-Flash/';

test('every Wiki page is reachable and all links to Pages and screenshots resolve', () => {
  const seen = new Set(['Home', '_Sidebar']);
  const shots = new Set();
  for (const page of seen) {
    const md = markdown(page);
    assert.match(page, /^(Home|_Sidebar|(?:EN|UK)-[a-zA-Z0-9-]+)$/);
    assert.ok(md.endsWith('<!-- Managed by Publish guides -->\n'));
    assert.doesNotMatch(
      md,
      /\/(?:Users|private\/tmp|home)\/|\b[A-HJ-NPR-Z0-9]{17}\b|\bsk-ant-|github_pat_|\bgh[pousr]_|-----BEGIN [A-Z ]*PRIVATE KEY|[\w.+-]+@[\w.-]+\.[a-z]+/
    );
    assert.doesNotMatch(md, /<script|<iframe|<form|[\u2013\u2014]|\{\w+\}|undefined|[ \t]+$/im);
    for (const [, url] of md.matchAll(/\]\((https:\/\/[^)]+)\)/g)) {
      if (url.startsWith(wikiUrl + '/')) seen.add(url.slice(wikiUrl.length + 1));
      if (!url.startsWith(siteUrl)) continue;
      const [path, fragment] = url.slice(siteUrl.length).split('#');
      const file = path.endsWith('/') ? path + 'index.html' : path;
      assert.ok(existsSync(join(site, file)), page + ' -> ' + url);
      if (fragment) assert.ok(read(file).includes(`id="${fragment}"`), url);
      if (file.endsWith('.webp')) shots.add(file);
    }
  }
  assert.deepEqual([...seen].map((name) => name + '.md').sort(), wikiPages.sort());
  assert.deepEqual(
    [...shots].sort(),
    files
      .filter((f) => f.endsWith('.webp'))
      .map((f) => f.replaceAll('\\', '/'))
      .sort()
  );
  for (const page of pages) assert.ok(read(page).includes('href="' + wikiUrl));
});

for (const lang of ['en', 'uk']) {
  test(lang + ' Wiki mirrors all walkthrough screens and procedure steps in order', () => {
    const prefix = lang.toUpperCase() + '-';
    const contents = markdown(prefix + 'Procedures');
    const manual = read(lang + '/app/index.html');
    const chapters = ['Garage', 'Recipe', 'Downloads', 'Drives', 'Steps', 'Help', 'Settings'];
    const screens = chapters.map((name) => markdown(prefix + name)).join('\n');
    const images = [
      ...manual.matchAll(
        /<h3>(.*?)<\/h3><p>(.*?)<\/p><\/figcaption>\s*<a href="\.\.\/\.\.\/(.*?)">/g
      )
    ];
    assert.equal(images.length, (manual.match(/<figure>/g) ?? []).length);
    assert.ok(images.length > 0);
    for (const [, title, body, image] of images) {
      assert.ok(
        screens.includes(
          '### ' + title + '\n\n' + body + '\n\n[![' + title + '](' + siteUrl + image + ')'
        ),
        image
      );
    }
    assert.ok(
      markdown(prefix + 'Steps').includes(
        JSON.parse(readFileSync('app/ui/messages/' + lang + '.json', 'utf8')).handbook.simulated
      )
    );
    for (const p of catalog.procedures) {
      const name = prefix + p.id.replace('/', '-');
      const md = markdown(name);
      const html = read(lang + '/' + p.id + '/index.html');
      assert.ok(contents.includes(wikiUrl + '/' + name + ')'));
      assert.ok(html.includes('href="' + wikiUrl + '/' + name + '"'));
      assert.ok(md.includes(siteUrl + lang + '/' + p.id + '/)'));
      assert.ok(md.includes(p.checked));
      const steps = [...html.matchAll(/<li class="[^"]+">([\s\S]*?)<\/li>/g)];
      assert.equal(steps.length, [...md.matchAll(/^\*\*\d+\. /gm)].length);
      let start = 0;
      for (const [, step] of steps) {
        const text = step.match(/<p>(.*?)<\/p>/s)[1];
        const offset = md.indexOf(text, start);
        assert.ok(offset >= 0, name);
        start = offset + text.length;
        for (const [, url] of step.matchAll(/href="([^"]+)"/g)) assert.ok(md.includes(url));
      }
    }
  });
}
