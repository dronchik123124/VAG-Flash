import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import AiSection from './AiSection.svelte';

const status = {
  has_key: false,
  keychain_available: true,
  model: 'claude-haiku-5-5',
  models: ['claude-haiku-5-5', 'claude-sonnet-5-5', 'claude-opus-5-5']
};

function setup(overrides: Partial<typeof status> = {}) {
  const onsave = vi.fn(() => Promise.resolve(true));
  render(AiSection, {
    status: { ...status, ...overrides },
    test: 'idle',
    testError: null,
    onsave,
    onremove: vi.fn(),
    ontest: vi.fn(),
    onmodel: vi.fn()
  });
  return { onsave };
}

describe('AiSection', () => {
  it('sends the key once and clears the field straight away', async () => {
    const { onsave } = setup();
    const field = screen.getByLabelText<HTMLInputElement>('Anthropic API key');
    expect(field.type).toBe('password');
    await userEvent.type(field, 'sk-ant-secret');
    await userEvent.click(screen.getByRole('button', { name: 'Save key' }));
    expect(onsave).toHaveBeenCalledWith('sk-ant-secret');
    expect(field.value).toBe('');
  });

  it('offers test and remove only when a key is saved', () => {
    setup();
    expect(screen.queryByRole('button', { name: 'Test key' })).toBeNull();
    expect(screen.getByText('No key saved.')).toBeTruthy();
  });

  it('does not claim that no key is saved before the answer', async () => {
    const props = {
      test: 'idle' as const,
      testError: null,
      onsave: vi.fn(() => Promise.resolve(true)),
      onremove: vi.fn(),
      ontest: vi.fn(),
      onmodel: vi.fn()
    };
    const { rerender } = render(AiSection, { status: null, ...props });
    expect(screen.queryByText('No key saved.')).toBeNull();
    expect(screen.getByText(/Checking for a saved key/)).toBeTruthy();
    await rerender({ status: null, failed: true, ...props });
    expect(screen.getByText('The saved key could not be checked.')).toBeTruthy();
  });

  it('shows the saved state without any part of the key', () => {
    setup({ has_key: true });
    expect(screen.getByText('A key is saved in the system keychain.')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Test key' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Remove key' })).toBeTruthy();
  });
});
