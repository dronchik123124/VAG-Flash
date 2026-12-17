import type { GoalsView_Serialize as View } from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';

export type Card = View['cards'][number];
export function stateText(state: Card['state'], view: View) {
  if (state === 'update' && view.route.length > 1) return m['availability.via']();
  return m[`availability.${state}`]();
}
