import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import ReportDialog from './ReportDialog.svelte';

const report = {
  title: 'Report: MST2_EU_VW_ZR_P0480T success',
  body: 'Train: MST2_EU_VW_ZR_P0480T\nResult: success\n',
  url: 'https://github.com/example/repo/issues/new?title=Report&labels=report'
};

const openExternal = vi.hoisted(() => vi.fn(() => Promise.resolve()));
vi.mock('#lib/external.ts', () => ({ openExternal }));
vi.mock('./prepare.svelte.ts', () => ({
  loadReport: vi.fn(() => Promise.resolve(report)),
  asIpcError: (e: unknown) => e
}));

describe('ReportDialog', () => {
  it('shows the text before it opens the issue page', async () => {
    const user = userEvent.setup();
    const onclose = vi.fn();
    render(ReportDialog, { jobId: 'job', onclose });

    expect(await screen.findByText(report.title)).toBeInTheDocument();
    expect(screen.getByText(/Result: success/)).toBeInTheDocument();
    expect(openExternal).not.toHaveBeenCalled();

    expect(screen.getByRole('button', { name: 'Cancel' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: 'Open GitHub' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(openExternal).toHaveBeenCalledWith(report.url);
    expect(onclose).toHaveBeenCalledOnce();
  });

  it('stays closed without a job', () => {
    render(ReportDialog, { jobId: null, onclose: vi.fn() });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});
