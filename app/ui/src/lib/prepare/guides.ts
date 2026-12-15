import type {
  Procedure_Serialize as Guide,
  StepView_Serialize as View,
  StepPart,
  Step_Serialize as Step,
  Locale
} from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';
import { roleLabel } from './labels.ts';

export function guideSteps(
  all: Guide[],
  procedure: Guide,
  family: string,
  locale: Locale,
  expert: boolean
): View[] {
  const result: View[] = [];
  const visited = new Set<string>();
  function text(value: string) {
    return value
      .replaceAll('{target_build}', m['guides.target']())
      .replaceAll('{firmware_label}', roleLabel('firmware'))
      .replaceAll('{toolbox_label}', roleLabel('toolbox'))
      .replaceAll('{maps_label}', roleLabel('maps'))
      .replaceAll('{extras_label}', roleLabel('extras'));
  }
  function append(p: Guide, part: StepPart, steps: Step[]) {
    for (const s of steps) {
      const w = s.when;
      if (w?.families?.length && !w.families.includes(family)) continue;
      if (w?.expert !== undefined && w.expert !== expert) continue;
      const conditions = [...(w?.trains ?? []), ...(w?.packages ?? [])];
      result.push({
        key: [p.id, part, s.id].join('/'),
        procedure: p.id,
        procedure_title: p.title[locale],
        part,
        id: s.id,
        kind: s.type,
        text: [conditions.join(', '), text(s.text[locale])].filter(Boolean).join(' · '),
        detail: s.detail ? text(s.detail[locale]) : null,
        menu: s.menu ?? [],
        duration: s.duration ?? null,
        sources: [...new Set([...s.sources, ...p.sources.map((c) => c.url)])]
      });
    }
  }
  function add(p: Guide) {
    if (visited.has(p.id)) return;
    visited.add(p.id);
    for (const id of p.before ?? []) {
      const pre = all.find((g) => g.id === id);
      if (pre) add(pre);
    }
    append(p, 'steps', p.steps);
    for (const part of ['if_it_fails', 'after_update'] as const) {
      const section = p[part];
      if (!section) continue;
      if (section.steps) append(p, part, section.steps);
      else {
        const ref = all.find((g) => g.id === section.procedure);
        if (ref) append(ref, part, ref.steps);
      }
    }
  }
  add(procedure);
  return result;
}
