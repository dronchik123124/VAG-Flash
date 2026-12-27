import type { GoalsView_Serialize as View } from '#lib/ipc/index.ts';
import { render, screen } from '@testing-library/svelte';
import { expect, it } from 'vitest';
import MapStatus from './MapStatus.svelte';

function view(installed: View['maps_installed'], newest = true): View {
  return {
    cards: [],
    firmware: null,
    newest_listed: null,
    maps_installed: installed,
    candidates: [],
    route: [],
    available: ['maps'],
    blocked: null,
    alpine_firmware_unavailable: false,
    maps: [
      {
        id: 'west',
        kind: 'maps',
        name: { en: 'West', uk: 'Захід' },
        version: '2710',
        release: { published: '2026-06', label: 'ECE 2027', data: '2026-02', newest },
        checked: '2026-12-26',
        reason: 'goal',
        files: [],
        role: 'maps',
        manual_logos: false,
        expert_only: false
      }
    ],
    delphi: true,
    notice: null
  };
}

it('names the month of the offered maps and says they are the newest', () => {
  render(MapStatus, { view: view(null) });
  expect(screen.getByText('Released in June 2026')).toBeInTheDocument();
  expect(screen.getByText('Newest')).toBeInTheDocument();
  expect(screen.getByText(/map data from February 2026/)).toBeInTheDocument();
  expect(screen.getByText(/checked Dec 26, 2026/)).toBeInTheDocument();
});

it('compares the maps in the car with them', () => {
  render(MapStatus, {
    view: view({
      entered: 'V03959828BN 2310',
      version: '2310',
      published: '2024-11',
      exact: true,
      label: null,
      newest: false
    })
  });
  expect(screen.getByText(/In your car: 2310/)).toHaveTextContent('November 2024');
  expect(screen.getByText('Out of date')).toBeInTheDocument();
});

it('does not call maps the newest when a newer release is known', () => {
  render(MapStatus, { view: view(null, false) });
  expect(screen.queryByText('Newest')).toBeNull();
  expect(screen.getByText('Newer ones exist')).toBeInTheDocument();
});
