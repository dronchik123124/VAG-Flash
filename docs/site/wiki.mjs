import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const repo = 'https://github.com/dronchik123124/VAG-Flash';
const wiki = repo + '/wiki';
const pages = 'https://dronchik123124.github.io/VAG-Flash';
const names = {
  car: 'Garage',
  plan: 'Recipe',
  files: 'Downloads',
  media: 'Drives',
  steps: 'Steps',
  help: 'Help',
  prefs: 'Settings'
};
const slug = (lang, id) => lang.toUpperCase() + '-' + (names[id] ?? id.replace('/', '-'));
const link = (name, url) => `[${name}](${url})`;
const blocks = (...parts) => parts.filter(Boolean).join('\n\n');
const notice = (text) => `> [!WARNING]\n> ${text}`;

export function wikiLink(lang, path) {
  if (!path) return wiki;
  return wiki + '/' + slug(lang, path === 'app/' ? 'car' : path.slice(0, -1));
}

export function buildWiki(dir, editions, { chapters, expert, escape, links, catalog }) {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  const save = (name, body) => {
    writeFileSync(join(dir, name + '.md'), body + '\n\n<!-- Managed by Publish guides -->\n', {
      flag: 'wx'
    });
  };
  const ids = Object.keys(chapters);
  const rows = [
    ['Start', (e) => e.label('start_here')],
    ...ids.map((id) => [id, (e) => e.chapter(id)]),
    ['Procedures', (e) => e.label('reference')],
    ['FAQ', (e) => e.label('faq')]
  ];
  const table = (cells) => '| ' + cells.join(' | ') + ' |';
  const contents = [
    table(['', ...editions.map((e) => e.language)]),
    table(['---', '---', '---']),
    ...rows.map(([id, title], i) =>
      table([
        i > 0 && i <= ids.length ? '0' + i : '',
        ...editions.map((e) => link(title(e), wiki + '/' + slug(e.lang, id)))
      ])
    )
  ].join('\n');
  const sites = editions.map((e) => link(e.label('title'), pages + '/' + e.lang + '/')).join(' · ');
  save(
    'Home',
    blocks(
      '## VAG Flash',
      ...editions.map((e) => e.label('intro')),
      contents,
      sites,
      `[![VAG Flash](${pages}/screens/dark.webp)](${pages}/screens/dark.webp)`
    )
  );
  save(
    '_Sidebar',
    blocks(
      '**[VAG Flash](' + wiki + ')**',
      ...editions.map((e) =>
        blocks(
          '**' + e.language + '**',
          rows.map(([id, title]) => '- ' + link(title(e), wiki + '/' + slug(e.lang, id))).join('\n')
        )
      )
    )
  );

  for (const e of editions) {
    const {
      lang,
      other,
      label,
      chapter,
      title,
      image,
      index,
      limits,
      fill,
      stepType,
      sectionsFor
    } = e;
    const alternate = editions.find((x) => x.lang === other);
    const local = (id, text) => link(text, wiki + '/' + slug(lang, id));
    const ref = (id) => local(id, rows.find(([key]) => key === id)[1](e));
    const procedure = (p) => local(p.id, title(p));
    const applicability = (p) =>
      [
        expert(p) ? `<strong>${e.expertLabel}</strong>` : '',
        limits(p.applies_to) || label('general')
      ]
        .filter(Boolean)
        .join(' · ');
    function page(id, heading, url, body) {
      const nav = [
        link(label('title'), wiki),
        link(alternate.language, wiki + '/' + slug(other, id)),
        link('GitHub Pages', pages + '/' + lang + '/' + url)
      ].join(' · ');
      const i = rows.findIndex(([key]) => key === id);
      const footer =
        i < 0
          ? ref('Procedures')
          : [rows[i - 1] && '‹ ' + ref(rows[i - 1][0]), rows[i + 1] && ref(rows[i + 1][0]) + ' ›']
              .filter(Boolean)
              .join(' · ');
      save(slug(lang, id), blocks(nav, '## ' + heading, body, '---', footer));
    }

    page(
      'Start',
      label('start_here'),
      'app/#car',
      blocks(
        label('installation'),
        link('GitHub Releases', repo + '/releases'),
        '**macOS** · ' + label('install_mac'),
        '**Windows** · ' + label('install_win'),
        '### ' + label('compatibility'),
        label('find_body'),
        label('add_body'),
        label('garage_body'),
        link(label('matrix'), repo + '#supported-units'),
        notice(label('risk')),
        local('car', label('start')) + ' · ' + ref('Procedures')
      )
    );
    page(
      'FAQ',
      label('faq'),
      'app/#help',
      [
        ['goal', 'goals_body', 'plan'],
        ['drive', 'drives_body', 'media'],
        ['guide', 'guides_body', 'help'],
        ['key', 'key_answer', 'prefs'],
        ['offline', 'offline_answer', 'help']
      ]
        .map(([key, answer, id]) => blocks('### ' + label('faq_' + key), label(answer), ref(id)))
        .join('\n\n')
    );

    for (const id of ids) {
      page(
        id,
        chapter(id),
        'app/#' + id,
        blocks(
          id === 'car' && label('manual'),
          label('example'),
          id === 'steps' && '**' + label('simulated') + '**',
          notice(label('risk')),
          ...chapters[id].map((name) => {
            const heading = label(name + '_title');
            const url = pages + '/screens/' + image(name) + '.webp';
            return blocks(
              '### ' + heading,
              label(name + '_body'),
              link('!' + link(heading, url), url)
            );
          })
        )
      );
    }

    page(
      'Procedures',
      label('reference'),
      '#catalog',
      blocks(
        label('catalog') + ' ' + escape(catalog.version),
        notice(label('risk')),
        label('scope'),
        ...index.map(([group, list]) =>
          blocks(
            '### ' + group,
            list
              .map((p) => '- ' + procedure(p) + '<br>' + applicability(p).replaceAll('*', '&#42;'))
              .join('\n')
          )
        )
      )
    );
    function step(s, i) {
      const condition = limits(s.when);
      return blocks(
        `**${i + 1}. ${stepType(s)}**`,
        condition && `<p><strong>${label('only')}</strong> · ${condition}</p>`,
        `<p>${fill(s.text)}</p>`,
        s.detail && `<p>${fill(s.detail)}</p>`,
        s.menu?.length && `<p><code>${s.menu.map(escape).join(' › ')}</code></p>`,
        s.sources?.length && links(s.sources)
      );
    }
    for (const p of catalog.procedures) {
      page(
        p.id,
        title(p),
        p.id + '/',
        blocks(
          '<p>' + applicability(p) + '</p>',
          notice(label('scope') + (p.verified ? '' : ' ' + label('unverified'))),
          ...sectionsFor(p).map(([, heading, shared, list]) =>
            blocks('### ' + heading, shared && procedure(shared), ...list.map(step))
          ),
          '### ' + label('source'),
          links(p.sources.map((s) => s.url)),
          label('checked') + ' · ' + escape(p.checked)
        )
      );
    }
  }
}
