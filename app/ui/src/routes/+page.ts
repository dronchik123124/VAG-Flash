import { resolve } from '$app/paths';
import { garage } from '#lib/garage/garage.svelte.ts';
import { redirect } from '@sveltejs/kit';

/** The first launch, and every one until a car is saved, opens the introduction. */
export async function load() {
  await garage.load();
  const empty = garage.cars.length === 0 && !garage.error;
  redirect(307, resolve(empty ? '/(app)/start' : '/(app)/garage'));
}
