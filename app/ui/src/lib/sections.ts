import BookOpen from '@lucide/svelte/icons/book-open';
import Compass from '@lucide/svelte/icons/compass';
import Car from '@lucide/svelte/icons/car';
import HardDrive from '@lucide/svelte/icons/hard-drive';
import ListChecks from '@lucide/svelte/icons/list-checks';
import MessageSquare from '@lucide/svelte/icons/message-square';
import Package from '@lucide/svelte/icons/package';
import Settings from '@lucide/svelte/icons/settings';
import { m } from '#lib/paraglide/messages.js';

const startSection = { route: '/(app)/start', icon: Compass, label: m['nav.start'] } as const;

const workSections = [
  { route: '/(app)/garage', icon: Car, label: m['nav.garage'] },
  { route: '/(app)/prepare', icon: ListChecks, label: m['nav.prepare'] },
  { route: '/(app)/library', icon: Package, label: m['nav.library'] },
  { route: '/(app)/drives', icon: HardDrive, label: m['nav.drives'] },
  { route: '/(app)/guides', icon: BookOpen, label: m['nav.guides'] },
  { route: '/(app)/assistant', icon: MessageSquare, label: m['nav.assistant'] }
] as const;

export const settingsSection = {
  route: '/(app)/settings',
  icon: Settings,
  label: m['nav.settings']
} as const;

export type Section = typeof startSection | (typeof workSections)[number] | typeof settingsSection;

/** The menu above Settings. The introduction leaves it once it is skipped. */
export function mainSections(startHidden: boolean): readonly Section[] {
  return startHidden ? workSections : [startSection, ...workSections];
}

/** The section a Ctrl/Cmd+digit shortcut points to: the digits follow the menu. */
export function shortcutSection(
  event: KeyboardEvent,
  isMac: boolean,
  startHidden: boolean
): Section | undefined {
  const modifier = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  if (!modifier || event.altKey || event.shiftKey) return undefined;
  const digit = Number(event.key);
  if (!Number.isInteger(digit) || digit < 1) return undefined;
  return [...mainSections(startHidden), settingsSection][digit - 1];
}
