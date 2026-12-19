import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import SettingsHost from '#lib/components/tests/SettingsHost.svelte';
import { m } from '#lib/paraglide/messages.js';

it('restores focus and translates the document title when the language changes', async () => {
  const user = userEvent.setup();
  render(SettingsHost);
  for (const language of ['uk', 'en'] as const) {
    const before = screen.getByRole('combobox', { name: m['settings.language']() });
    before.focus();
    await user.selectOptions(before, language);
    expect(document.documentElement.lang).toBe(language);
    const after = screen.getByRole('combobox', { name: m['settings.language']() });
    expect(after).not.toBe(before);
    expect(after).toHaveFocus();
    expect(after).toHaveValue(language);
    expect(document.title).toBe(m['nav.settings']() + ' - ' + m.app_name());
  }
});
