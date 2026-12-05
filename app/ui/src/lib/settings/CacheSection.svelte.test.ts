import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { CacheInfo } from './cache.svelte.ts';
import CacheSection from './CacheSection.svelte';

const info: CacheInfo = {
  path: '/cache/packages',
  is_default: true,
  used: 12_500_000_000,
  partial: 0,
  files: 3,
  free: 200_000_000_000
};

function setup(overrides: Partial<CacheInfo> = {}) {
  const props = {
    info: { ...info, ...overrides },
    onchoose: vi.fn(),
    ondefault: vi.fn(),
    onclear: vi.fn()
  };
  render(CacheSection, props);
  return { ...props, user: userEvent.setup() };
}

describe('CacheSection', () => {
  it('shows the folder, size and free space', () => {
    setup();
    expect(screen.getByText('/cache/packages')).toBeInTheDocument();
    expect(screen.getByText('12.5 GB')).toBeInTheDocument();
    expect(screen.getByText('200 GB')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /default/i })).not.toBeInTheDocument();
  });

  it('offers the default folder only when another one is set', async () => {
    const { user, ondefault } = setup({ is_default: false });
    await user.click(screen.getByRole('button', { name: /use default/i }));
    expect(ondefault).toHaveBeenCalledOnce();
  });

  it('asks before clearing', async () => {
    const { user, onclear } = setup();
    await user.click(screen.getByRole('button', { name: /clear cache/i }));
    expect(onclear).not.toHaveBeenCalled();
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveAccessibleDescription(/12.5 GB/);
    await user.click(screen.getByRole('button', { name: /delete downloads/i }));
    expect(onclear).toHaveBeenCalledOnce();
  });

  it('cannot clear an empty cache', () => {
    setup({ used: 0, files: 0 });
    expect(screen.getByRole('button', { name: /clear cache/i })).toBeDisabled();
  });
});
