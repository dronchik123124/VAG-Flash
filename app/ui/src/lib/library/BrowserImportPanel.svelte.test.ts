import { IpcError } from '#lib/ipc/index.ts';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { applyEvent, finished, initialView, type ImportView } from './browserImport.ts';
import BrowserImportPanel from './BrowserImportPanel.svelte';

function setup(view: ImportView, extra: { running?: boolean; error?: IpcError | null } = {}) {
  const props = {
    view,
    running: extra.running ?? true,
    error: extra.error ?? null,
    onchoose: vi.fn(),
    oncancel: vi.fn(),
    onconfirm: vi.fn(),
    ondismiss: vi.fn()
  };
  render(BrowserImportPanel, props);
  return { ...props, user: userEvent.setup() };
}

describe('BrowserImportPanel', () => {
  it('names the file and its size while waiting', async () => {
    const { user, onchoose, oncancel } = setup(initialView('maps.7z', 1_500_000_000));
    expect(screen.getByRole('status')).toHaveTextContent('Waiting for maps.7z (1.5 GB)');
    await user.click(screen.getByRole('button', { name: 'Choose file manually' }));
    expect(onchoose).toHaveBeenCalledOnce();
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(oncancel).toHaveBeenCalledOnce();
  });

  it('does not call a file picked on disk a browser download', () => {
    setup({ ...initialView('K2161.7z', null, true), phase: 'inspecting' });
    expect(
      screen.getByRole('heading', { name: 'Import a file from this computer' })
    ).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Download in your browser' })).toBeNull();
  });

  it('leaves the size out when the catalog has none', () => {
    setup(initialView('maps.7z', null));
    expect(screen.getByRole('status')).toHaveTextContent(/^Waiting for maps\.7z$/);
  });

  it('shows a download in progress', () => {
    setup(
      applyEvent(initialView('maps.7z', 2_000_000), {
        kind: 'downloading',
        name: 'maps.7z.crdownload',
        size: 500_000
      })
    );
    expect(screen.getByText('Download in progress: 500 kB so far.')).toBeInTheDocument();
  });

  it('shows checking progress and blocks manual choice meanwhile', () => {
    setup(
      applyEvent(initialView('maps.7z', 1000), {
        kind: 'checking',
        name: 'maps.7z',
        done: 250,
        total: 1000
      })
    );
    const bar = screen.getByRole('progressbar', { name: 'Checking maps.7z' });
    expect(bar).toHaveAttribute('aria-valuenow', '250');
    expect(screen.getByRole('button', { name: 'Choose file manually' })).toBeDisabled();
  });

  it('explains why a file was turned down and keeps waiting', () => {
    setup(
      applyEvent(initialView('maps.7z', 1000), {
        kind: 'rejected',
        name: 'maps (1).7z',
        reason: { kind: 'wrong_hash' }
      })
    );
    expect(screen.getByText(/maps \(1\)\.7z does not match the expected checksum/)).toBeVisible();
    expect(screen.getByRole('status')).toHaveTextContent('Waiting for maps.7z');
  });

  it('asks before using a file the catalog has no hash for', async () => {
    const view = applyEvent(initialView('maps.7z', null), {
      kind: 'needs_confirmation',
      name: 'maps.7z',
      size: 1000,
      sha256: 'ab'.repeat(32)
    });
    const { user, onconfirm } = setup(view);
    expect(screen.getByText('Unverified source')).toBeVisible();
    expect(screen.getByText('ab'.repeat(32))).toBeVisible();
    await user.keyboard('{Tab}{Tab}{Tab}');
    expect(screen.getByRole('button', { name: 'Keep waiting' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(onconfirm).toHaveBeenLastCalledWith(false);
    await user.tab({ shift: true });
    expect(screen.getByRole('button', { name: 'Use this file' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(onconfirm).toHaveBeenLastCalledWith(true);
  });

  it('reports the result, flagging unverified files', () => {
    const result = { package: 'p', file: 'maps.7z', size: 1, sha256: 'ab', verified: false };
    setup(finished(initialView('maps.7z', 1), result), { running: false });
    expect(screen.getByText(/marked as an unverified source/)).toBeVisible();
    expect(screen.queryByRole('button', { name: 'Choose file manually' })).toBeNull();
  });

  it('shows a failure through the error messages', async () => {
    const error = new IpcError({ code: 'import_busy', params: {} });
    const { user, ondismiss } = setup(
      { ...initialView('maps.7z', 1), phase: 'failed' },
      { running: false, error }
    );
    expect(screen.getByText(/already being watched/)).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Close' }));
    expect(ondismiss).toHaveBeenCalledOnce();
  });
});
