import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { garage, type Car } from './garage.svelte.ts';
import NavigationQuestion from './NavigationQuestion.svelte';

const car: Car = {
  id: 'a',
  name: 'Touran',
  brand: 'volkswagen',
  model: null,
  year: 2016,
  train: 'MST2_EU_VW_E0220D',
  mu_version: 'MU0624',
  hardware_part_number: '3Q0035846',
  hardware_version: null,
  navigation: null,
  nav_button: null,
  component_versions: { maps: '1910' },
  notes: 'second key',
  created: '2026-01-01T00:00:00Z',
  updated: '2026-01-01T00:00:00Z'
};

afterEach(() => vi.restoreAllMocks());

it('saves the answer and keeps every other detail of the car', async () => {
  const update = vi.spyOn(garage, 'update').mockResolvedValue({ ...car, navigation: true });
  render(NavigationQuestion, { car });
  await userEvent.click(screen.getByRole('button', { name: 'Yes' }));
  const { id, created, updated, ...input } = car;
  expect(created).toBe(updated);
  expect(update).toHaveBeenCalledWith(id, { ...input, navigation: true });
});
