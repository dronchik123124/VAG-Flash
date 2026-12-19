import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ARM_DELAY_MS } from './confirm.ts';
import type { Drive } from './drives.svelte.ts';
import FormatDialog from './FormatDialog.svelte';

const drive: Drive = {
  id: 'disk4',
  os_path: '/dev/rdisk4',
  model: 'SanDisk Ultra',
  vendor: 'SanDisk',
  size: 31_037_849_600,
  bus: 'usb',
  label: 'OLD',
  mount_points: []
};

function setup() {
  let t = 10_000;
  const clock = { now: () => t, advance: (ms: number) => (t += ms) };
  const onconfirm = vi.fn();
  const onclose = vi.fn();
  render(FormatDialog, { open: true, drive, onclose, onconfirm, now: clock.now });
  const user = userEvent.setup();
  const erase = () => screen.getByRole('button', { name: /erase/i });
  // The dialog moves focus on open; wait for that before focusing anything else.
  const focusErase = async () => {
    await vi.waitFor(() => {
      expect(screen.getByRole('textbox', { name: /label/i })).toHaveFocus();
    });
    erase().focus();
    expect(erase()).toHaveFocus();
  };
  return { user, clock, onconfirm, onclose, erase, focusErase };
}

describe('FormatDialog', () => {
  it('names the drive and says it will be erased', async () => {
    setup();
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveAccessibleDescription(/SanDisk Ultra \(31 GB, OLD\).*erased/);
  });

  it('does not start on the danger button, so Enter from the first focus cannot confirm', async () => {
    const { user, onconfirm, erase } = setup();
    await vi.waitFor(() => {
      expect(screen.getByRole('textbox', { name: /label/i })).toHaveFocus();
    });
    expect(erase()).not.toHaveFocus();
    await user.keyboard('{Enter}');
    expect(onconfirm).not.toHaveBeenCalled();
  });

  it('cannot be confirmed with a single Enter press on the danger button', async () => {
    const { user, onconfirm, erase, focusErase } = setup();
    await focusErase();
    await user.keyboard('{Enter}');
    expect(onconfirm).not.toHaveBeenCalled();
    expect(erase()).toHaveAccessibleName(/click again/i);
  });

  it('can reach and cancel an armed format entirely by keyboard', async () => {
    const { user, onclose, onconfirm, erase } = setup();
    await vi.waitFor(() => {
      expect(screen.getByRole('textbox', { name: /label/i })).toHaveFocus();
    });
    await user.keyboard('{Tab}{Tab}{Tab}{Tab}');
    expect(erase()).toHaveFocus();
    await user.keyboard('{Enter}{Escape}');
    expect(onclose).toHaveBeenCalledOnce();
    expect(onconfirm).not.toHaveBeenCalled();
  });

  it('ignores a held or doubled Enter', async () => {
    const { user, onconfirm, clock, focusErase } = setup();
    await focusErase();
    await user.keyboard('{Enter}');
    clock.advance(40);
    await user.keyboard('{Enter}');
    clock.advance(40);
    await user.keyboard('{Enter}');
    expect(onconfirm).not.toHaveBeenCalled();
  });

  it('confirms on a second deliberate click with the chosen options', async () => {
    const { user, onconfirm, erase, clock } = setup();
    await user.selectOptions(screen.getByRole('combobox', { name: /cluster/i }), '4096');
    await user.click(screen.getByRole('checkbox', { name: /capacity/i }));
    await user.click(erase());
    expect(onconfirm).not.toHaveBeenCalled();
    clock.advance(ARM_DELAY_MS);
    await user.click(erase());
    expect(onconfirm).toHaveBeenCalledExactlyOnceWith({
      label: 'VAGFLASH',
      cluster_size: 4096,
      capacity_check: true
    });
  });

  it('asks again after an option changes', async () => {
    const { user, onconfirm, erase, clock } = setup();
    await user.click(erase());
    clock.advance(ARM_DELAY_MS);
    await user.click(screen.getByRole('checkbox', { name: /capacity/i }));
    await user.click(erase());
    expect(onconfirm).not.toHaveBeenCalled();
  });

  it('refuses an invalid label', async () => {
    const { user, erase } = setup();
    const field = screen.getByRole('textbox', { name: /label/i });
    await user.clear(field);
    await user.type(field, 'lower');
    expect(erase()).toBeDisabled();
  });
});
