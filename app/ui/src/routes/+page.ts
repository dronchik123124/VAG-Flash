import { resolve } from '$app/paths';
import { garage } from '#lib/garage/garage.svelte.ts';
import { start } from '#lib/start/start.svelte.ts';
import { redirect } from '@sveltejs/kit';

/** Every launch until a car is saved opens the introduction, unless it was skipped. */
export async function load() {
  await Promise.all([garage.load(), start.sync()]);
  const empty = garage.cars.length === 0 && !garage.error;
  redirect(307, resolve(empty && !start.hidden ? '/(app)/start' : '/(app)/garage'));
}
