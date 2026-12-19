import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import SegmentedControl from './SegmentedControl.svelte';

const options = [
  { value: 'system', label: 'System' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' }
];

function setup() {
  const onchange = vi.fn();
  render(SegmentedControl, { options, value: 'system', label: 'Theme', onchange });
  return { onchange, user: userEvent.setup() };
}

describe('SegmentedControl', () => {
  it('is a named radio group with one checked radio', () => {
    setup();
    expect(screen.getByRole('radiogroup', { name: 'Theme' })).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'false');
  });

  it('is a single tab stop on the checked radio', async () => {
    const { user } = setup();
    expect(screen.getByRole('radio', { name: 'System' })).toHaveAttribute('tabindex', '0');
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('tabindex', '-1');
    await user.tab();
    expect(screen.getByRole('radio', { name: 'System' })).toHaveFocus();
    await user.tab();
    expect(document.body).toHaveFocus();
  });

  it('moves and selects with arrow keys, wrapping at the ends', async () => {
    const { user, onchange } = setup();
    await user.tab();
    await user.keyboard('{ArrowRight}');
    const light = screen.getByRole('radio', { name: 'Light' });
    expect(light).toHaveFocus();
    expect(light).toHaveAttribute('aria-checked', 'true');
    expect(onchange).toHaveBeenLastCalledWith('light');

    await user.keyboard('{ArrowLeft}{ArrowLeft}');
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveFocus();
    expect(onchange).toHaveBeenLastCalledWith('dark');

    await user.keyboard('{Home}');
    expect(screen.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true');
    await user.keyboard('{End}');
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true');
  });

  it('does not change the setting during VoiceOver navigation', async () => {
    const { user, onchange } = setup();
    await user.tab();
    await user.keyboard('{Control>}{Alt>}{ArrowRight}{/Alt}{/Control}');
    expect(screen.getByRole('radio', { name: 'System' })).toHaveFocus();
    expect(onchange).not.toHaveBeenCalled();
  });

  it('selects on click', async () => {
    const { user, onchange } = setup();
    await user.click(screen.getByRole('radio', { name: 'Dark' }));
    expect(onchange).toHaveBeenCalledWith('dark');
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true');
  });
});
