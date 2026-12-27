import type {
  Goal,
  JobView_Serialize as JobView,
  Locale,
  PrepareStage,
  Text
} from '#lib/ipc/index.ts';

export const WIZARD_STEPS = ['unit', 'goals', 'recipe', 'download', 'drives', 'steps'] as const;
export type WizardStep = (typeof WIZARD_STEPS)[number];

/** Package goals in the order the engine installs them. */
export const PACKAGE_GOALS: Goal[] = [
  'firmware',
  'toolbox',
  'maps',
  'poi',
  'logos',
  'station_database',
  'gracenote'
];

export function visibleGoals(expert: boolean): Goal[] {
  return expert ? [...PACKAGE_GOALS, 'activation', 'region_conversion'] : PACKAGE_GOALS;
}

/** Goals that are still valid after expert mode was turned off. */
export function keepGoals(goals: Goal[], expert: boolean): Goal[] {
  const visible = visibleGoals(expert);
  return goals.filter((g) => visible.includes(g));
}

export function toggleGoal(goals: Goal[], goal: Goal, on: boolean): Goal[] {
  const rest = goals.filter((g) => g !== goal);
  if (!on) return rest;
  // Keep the order stable so the plan request does not change with click order.
  return visibleGoals(true).filter((g) => g === goal || rest.includes(g));
}

export function stepOfStage(stage: PrepareStage): WizardStep {
  switch (stage) {
    case 'download':
      return 'download';
    case 'drives':
      return 'drives';
    case 'steps':
    case 'done':
      return 'steps';
  }
}

const STAGE_ORDER: PrepareStage[] = ['download', 'drives', 'steps', 'done'];

/** True when the job has got as far as `step`, so the stepper may show it. */
export function reached(job: JobView, step: WizardStep): boolean {
  const index = WIZARD_STEPS.indexOf(step);
  if (index <= WIZARD_STEPS.indexOf('recipe')) return true;
  const stage = step as PrepareStage;
  return STAGE_ORDER.indexOf(job.stage) >= STAGE_ORDER.indexOf(stage);
}

export type StepState = 'done' | 'current' | 'upcoming';

export function stepStates(current: WizardStep): StepState[] {
  const at = WIZARD_STEPS.indexOf(current);
  return WIZARD_STEPS.map((_, i) => (i < at ? 'done' : i === at ? 'current' : 'upcoming'));
}

/** Drives of the recipe that are not written or confirmed yet. */
export function openDrives(job: JobView): number[] {
  return job.recipe.drives
    .map((d) => d.index)
    .filter((index) => !job.drives.some((d) => d.index === index));
}

export function missingFiles(job: JobView): { package: string; file: string }[] {
  return job.recipe.packages.flatMap((p) =>
    p.files
      .filter((f) => !job.files.some((r) => r.package === p.id && r.name === f.name))
      .map((f) => ({ package: p.id, file: f.name }))
  );
}

export function unfinished(job: JobView): boolean {
  return job.outcome === null;
}

/** Arrow keys move one step; the index stays inside the list. */
/** The last confirmed firmware stage of a journey still holds goals put aside for later. */
export function hasDeferred(job: JobView): boolean {
  const journey = job.journey;
  return (
    job.outcome === 'success' && !!journey?.confirmed && !journey.next && journey.review.length > 0
  );
}

export function moveStep(index: number, count: number, key: string): number {
  if (count === 0) return 0;
  const delta = key === 'ArrowRight' ? 1 : key === 'ArrowLeft' ? -1 : 0;
  return Math.min(count - 1, Math.max(0, index + delta));
}

/**
 * What to do when something goes wrong is not a step on the way: it is shown
 * next to the steps of its procedure. A guide made of nothing else is shown
 * as it is.
 */
export function splitSteps<T extends { part: string }>(steps: T[]): { main: T[]; trouble: T[] } {
  const main = steps.filter((s) => s.part !== 'if_it_fails');
  if (main.length === 0) return { main: steps, trouble: [] };
  return { main, trouble: steps.filter((s) => s.part === 'if_it_fails') };
}

/** Where to open the steps: the first one not ticked, or the last. */
export function firstOpenStep(keys: string[], done: string[]): number {
  const open = keys.findIndex((k) => !done.includes(k));
  return open === -1 ? Math.max(0, keys.length - 1) : open;
}

export function localized(text: Text | null | undefined, locale: Locale): string {
  if (!text) return '';
  return locale === 'uk' ? text.uk : text.en;
}

/** Only http(s) links from the catalog are opened. */
export function safeLink(url: string): boolean {
  return /^https?:\/\//i.test(url);
}

export function totalSize(sizes: (number | null | undefined)[]): {
  bytes: number;
  complete: boolean;
} {
  let bytes = 0;
  let complete = true;
  for (const size of sizes) {
    if (size === null || size === undefined) complete = false;
    else bytes += size;
  }
  return { bytes, complete };
}
