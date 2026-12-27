import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { buildWiki, wikiLink } from './wiki.mjs';

const source = dirname(fileURLToPath(import.meta.url));
const root = resolve(source, '../..');
const output = join(root, 'target/site');
const json = (path) => JSON.parse(readFileSync(join(root, path), 'utf8'));
const catalog = json('target/site-input/catalog.json');
const procedures = new Map(catalog.procedures.map((p) => [p.id, p]));
const expert = (p) =>
  p.expert_only || catalog.packages.some((pkg) => pkg.expert_only && pkg.procedure === p.id);

const chapters = {
  car: ['empty', 'find', 'add', 'photo', 'equipment', 'garage', 'updates', 'delete'],
  plan: ['unit', 'goals', 'recipe', 'warnings'],
  files: ['download', 'browser', 'manual', 'resume', 'history', 'library', 'database'],
  media: ['drives', 'target'],
  steps: ['steps', 'problem', 'result', 'report'],
  help: ['guides', 'menu', 'qr', 'assistant', 'lookup'],
  prefs: ['settings', 'dark']
};
const groups = {
  find: ['find-train', 'card'],
  flash: ['firmware', 'recovery', 'after-update'],
  data: ['maps', 'poi'],
  radio: ['logos', 'gracenote', 'skins'],
  tools: ['developer-mode', 'toolbox', 'activation', 'region-conversion']
};

function escape(value) {
  if (typeof value !== 'string' || !value.trim()) throw Error('Missing guide text');
  return value
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replace(/[\u2013\u2014]/g, '-');
}

function links(urls) {
  return [...new Set(urls)]
    .map((url) => {
      const parsed = new URL(url);
      if (!['https:', 'http:'].includes(parsed.protocol) || parsed.username || parsed.password)
        throw Error('Invalid source URL');
      return `<a href="${escape(url)}">${escape(parsed.hostname)}</a>`;
    })
    .join(' · ');
}

function save(path, html) {
  const file = join(output, path, 'index.html');
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, html);
}

function generate(lang) {
  const m = json(`app/ui/messages/${lang}.json`);
  const t = m.handbook;
  const other = lang === 'uk' ? 'en' : 'uk';
  const title = (p) => escape(p.title[lang]);
  const family = (id) => escape(catalog.families.find((f) => f.id === id).name[lang]);
  const badge = (text) => `<span class="badge">${escape(text)}</span>`;
  const chapter = (id) => escape(t[`chapter_${id}`]);
  const label = (id) => escape(t[id]);
  const ids = Object.keys(chapters);
  const contents = (prefix = '') =>
    ids
      .map((id, i) => `<a href="${prefix}#${id}"><span>0${i + 1}</span>${chapter(id)}</a>`)
      .join('');
  const image = (id) => (lang === 'uk' && ['qr', 'garage'].includes(id) ? 'uk' + id : id);

  const index = Object.entries(groups).map(([key, topics]) => [
    label(key),
    topics.flatMap((topic) => catalog.procedures.filter((p) => p.id.startsWith(topic + '/')))
  ]);

  function page(path, heading, body, atRoot = false) {
    const base = atRoot ? 'en/' : '../'.repeat(path.split('/').filter(Boolean).length);
    const assets = atRoot ? '' : base + '../';
    return `<!doctype html>
<html lang="${lang}" data-theme="system">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self'; style-src 'self'; base-uri 'none'; form-action 'none'">
<title>${heading} · VAG Flash</title>
<link rel="icon" href="${assets}icon.svg">
<link rel="stylesheet" href="${assets}tokens.css">
<link rel="stylesheet" href="${assets}site.css">
</head>
<body id="top">
<header><div class="wrap bar">
<a class="brand" href="${base || './'}"><img width="32" height="32" src="${assets}icon.svg" alt="">VAG Flash</a>
<nav><a href="${base}app/">${label('walk')}</a><a href="${base}#catalog">${label('reference')}</a></nav>
<a class="lang" lang="${other}" hreflang="${other}" href="${assets}${other}/${path}">${m.settings['language_' + other]}</a>
</div></header>
<main class="wrap">${body}</main>
<footer class="wrap bar"><a href="#top">${label('top')}</a><span>${label('catalog')} ${escape(catalog.version)}</span>
<a href="${wikiLink(lang, path)}">GitHub Wiki</a>
<a href="https://github.com/dronchik123124/VAG-Flash">GitHub</a></footer>
</body></html>
`;
  }

  function limits(rule) {
    if (!rule) return '';
    return [
      rule.families?.map(family).join(', '),
      rule.brands?.map((id) => escape(m.brand[id])).join(', '),
      rule.trains?.map((id) => `<code>${escape(id)}</code>`).join(', '),
      rule.packages
        ?.map((id) => escape(catalog.packages.find((p) => p.id === id).name[lang]))
        .join(', '),
      rule.expert === undefined ? '' : escape(rule.expert ? m.settings.expert : t.normal)
    ]
      .filter(Boolean)
      .join(' · ');
  }

  function fill(value) {
    return escape(value[lang]).replace(/\{(\w+)\}/g, (_, key) => {
      const name = key === 'target_build' ? 'build' : 'role_' + key.replace(/_label$/, '');
      return `<strong>‹${label(name)}›</strong>`;
    });
  }

  function stepType(s) {
    return `${escape(m.steps['kind_' + s.type])}${s.duration ? ' · ' + escape(m.steps.duration.replace('{minutes}', s.duration)) : ''}`;
  }

  function steps(list) {
    return `<ol class="steps">${list
      .map((s) => {
        const condition = limits(s.when);
        return `<li class="${escape(s.type)}">
      <div class="type">${stepType(s)}</div>
      ${condition ? `<p class="condition">${label('only')} · ${condition}</p>` : ''}
      <p>${fill(s.text)}</p>${s.detail ? `<p class="muted">${fill(s.detail)}</p>` : ''}
      ${s.menu?.length ? `<p class="menu">${s.menu.map(escape).join(' › ')}</p>` : ''}
      ${s.sources?.length ? `<div class="sources">${links(s.sources)}</div>` : ''}
      </li>`;
      })
      .join('')}</ol>`;
  }

  function sectionsFor(p) {
    const sections = [];
    const visited = new Set();
    function add(q) {
      if (visited.has(q.id)) return;
      visited.add(q.id);
      for (const id of q.before ?? []) add(procedures.get(id));
      const pre = q !== p;
      sections.push([
        pre ? q.id.replace('/', '-') : 'steps',
        pre ? label('before') + ' · ' + title(q) : escape(m.steps.part_steps),
        pre ? q : null,
        q.steps
      ]);
    }
    add(p);
    for (const part of ['if_it_fails', 'after_update']) {
      const section = p[part];
      if (!section) continue;
      const shared = section.procedure ? procedures.get(section.procedure) : null;
      sections.push([
        part,
        escape(m.steps['part_' + part]),
        shared,
        shared?.steps ?? section.steps
      ]);
    }
    return sections;
  }

  function procedure(p) {
    const sections = sectionsFor(p);
    const link = (q) => (q ? `<a href="../../${q.id}/">${title(q)}</a>` : '');
    return `<article class="reader">
      <a href="../../#catalog">‹ ${label('reference')}</a>
      <h1>${title(p)}</h1>
      ${expert(p) ? badge(m.prepare.recipe_expert_only) : ''}
      <p>${limits(p.applies_to) || label('general')}</p>
      <div class="notice">${label('scope')} ${p.verified ? '' : label('unverified')}</div>
      <nav class="jump">${sections.map(([id, name]) => `<a href="#${id}">${name}</a>`).join('')}</nav>
      ${sections.map(([id, name, q, list]) => `<section id="${id}"><h2>${name}</h2>${link(q)}${steps(list)}</section>`).join('')}
      <h2>${label('source')}</h2><p>${links(p.sources.map((s) => s.url))}</p>
      <p class="muted">${label('checked')} · <time>${escape(p.checked)}</time></p>
    </article>`;
  }

  function landing(atRoot) {
    const prefix = atRoot ? 'en/' : '';
    const entries = index
      .map(([name, rows]) => {
        return `<section class="group"><h3>${name}</h3><div>${rows
          .map(
            (p) =>
              `<a class="entry" href="${prefix}${p.id}/"><strong>${title(p)}</strong>
      <small>${expert(p) ? badge(m.prepare.recipe_expert_only) : ''} ${limits(p.applies_to) || label('general')}</small></a>`
          )
          .join('')}</div></section>`;
      })
      .join('');
    const home = `<section class="hero"><div><h1>${label('title')}</h1><p>${label('intro')}</p>
    <a class="cta" href="${prefix}app/#car">${label('start')} ›</a></div>
    <a href="${prefix}app/#car"><img src="${atRoot ? '' : '../'}screens/${image('garage')}.webp" alt="${label('garage_title')}"></a></section>
    <h2>${label('walk')}</h2><nav class="chapters">${contents(prefix + 'app/')}</nav>
    <h2 id="catalog">${label('reference')} <small>${procedures.size}</small></h2>
    <p class="notice">${label('risk')}</p>${entries}`;
    save(atRoot ? '' : lang, page('', label('title'), home, atRoot));
  }
  landing(false);
  if (lang === 'en') landing(true);

  const manual = `<div class="manual"><aside><nav class="chapters">${contents()}</nav></aside>
    <article><h1>${label('walk')}</h1><p>${label('manual')}</p><p class="notice">${label('example')} ${label('risk')}</p>
    ${ids
      .map(
        (id, i) => `<section id="${id}"><h2><span>0${i + 1}</span> ${chapter(id)}</h2>
      ${id === 'steps' ? `<p class="notice">${label('simulated')}</p>` : ''}
      ${chapters[id]
        .map((name) => {
          const file = `../../screens/${image(name)}.webp`;
          return `<figure><figcaption><h3>${label(name + '_title')}</h3><p>${label(name + '_body')}</p></figcaption>
          <a href="${file}"><img loading="lazy" src="${file}" alt="${label(name + '_title')}"></a></figure>`;
        })
        .join('')}</section>`
      )
      .join('')}</article></div>`;
  save(lang + '/app', page('app/', label('walk'), manual));
  for (const p of catalog.procedures) {
    if (!/^[a-z0-9-]+\/[a-z0-9-]+$/.test(p.id)) throw Error('Unexpected guide ID');
    save(lang + '/' + p.id, page(p.id + '/', title(p), procedure(p)));
  }
  return {
    lang,
    other,
    label,
    image,
    chapter,
    index,
    title,
    limits,
    fill,
    sectionsFor,
    stepType,
    language: escape(m.settings['language_' + lang]),
    expertLabel: escape(m.prepare.recipe_expert_only)
  };
}

rmSync(output, { recursive: true, force: true });
mkdirSync(join(output, 'screens'), { recursive: true });
for (const file of ['site.css', '../assets/icon.svg', '../../app/ui/src/lib/styles/tokens.css']) {
  copyFileSync(join(source, file), join(output, basename(file)));
}
for (const name of [...Object.values(chapters).flat(), 'ukgarage', 'ukqr']) {
  const file = `screens/${name}.webp`;
  copyFileSync(join(source, file), join(output, file));
}
const editions = ['en', 'uk'].map(generate);
buildWiki(join(root, 'target/wiki'), editions, { chapters, expert, escape, links, catalog });
console.log(`${procedures.size} guides in English and Ukrainian in ${relative(root, output)}`);
