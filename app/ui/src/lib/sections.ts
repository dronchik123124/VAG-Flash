import BookOpen from '@lucide/svelte/icons/book-open';
import Compass from '@lucide/svelte/icons/compass';
import Car from '@lucide/svelte/icons/car';
import HardDrive from '@lucide/svelte/icons/hard-drive';
import ListChecks from '@lucide/svelte/icons/list-checks';
import MessageSquare from '@lucide/svelte/icons/message-square';
import Package from '@lucide/svelte/icons/package';
import Palette from '@lucide/svelte/icons/palette';
import Settings from '@lucide/svelte/icons/settings';
import { m } from '#lib/paraglide/messages.js';

export const mainSections = [
  { route: '/(app)/start', icon: Compass, label: m['nav.start'] },
  { route: '/(app)/garage', icon: Car, label: m['nav.garage'] },
  { route: '/(app)/prepare', icon: ListChecks, label: m['nav.prepare'] },
  { route: '/(app)/library', icon: Package, label: m['nav.library'] },
  { route: '/(app)/drives', icon: HardDrive, label: m['nav.drives'] },
  { route: '/(app)/skins', icon: Palette, label: m['nav.skins'] },
  { route: '/(app)/guides', icon: BookOpen, label: m['nav.guides'] },
  { route: '/(app)/assistant', icon: MessageSquare, label: m['nav.assistant'] }
] as const;

export const settingsSection = {
  route: '/(app)/settings',
  icon: Settings,
  label: m['nav.settings']
} as const;

/** Sidebar order; Ctrl/Cmd+1..9 follows it. */
export const sections = [...mainSections, settingsSection] as const;

export type Section = (typeof sections)[number];

/** Index of the section a Ctrl/Cmd+digit shortcut points to, or undefined. */
export function shortcutSection(event: KeyboardEvent, isMac: boolean): number | undefined {
  const modifier = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  if (!modifier || event.altKey || event.shiftKey) return undefined;
  const digit = Number(event.key);
  return Number.isInteger(digit) && digit >= 1 && digit <= sections.length ? digit - 1 : undefined;
}
