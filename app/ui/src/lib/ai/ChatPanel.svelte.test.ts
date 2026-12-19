import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import ChatPanel from './ChatPanel.svelte';
import { Chat } from './chat.svelte.ts';

it('reserves Ctrl+Enter and Cmd+Enter for ready questions and preserves drafts', async () => {
  const user = userEvent.setup();
  const chat = new Chat(() =>
    Promise.resolve({
      id: 'session',
      kind: 'assistant',
      context: '',
      model: 'test',
      links: []
    } as const)
  );
  await chat.start();
  const ask = vi.spyOn(chat, 'ask').mockResolvedValue();
  render(ChatPanel, { chat, placeholder: 'Question' });
  await user.keyboard('{Tab}{Tab}');
  const field = screen.getByRole('textbox');
  expect(field).toHaveFocus();
  await user.keyboard('Maps{Control>}{Alt>}{Enter}{/Alt}{/Control}');
  expect(ask).not.toHaveBeenCalled();
  await user.keyboard('{Control>}{Enter}{/Control}');
  expect(ask).toHaveBeenCalledOnce();
  chat.turns = [{ question: 'Maps', answer: '', finish: null, usage: null, error: null }];
  await user.keyboard('Logos{Meta>}{Enter}{/Meta}');
  expect(ask).toHaveBeenCalledOnce();
  expect(field).toHaveValue('Logos');
  chat.turns = [];
  await user.keyboard('{Meta>}{Enter}{/Meta}');
  expect(ask).toHaveBeenLastCalledWith('Logos');
});
