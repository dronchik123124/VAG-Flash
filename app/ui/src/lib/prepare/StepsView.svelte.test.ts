import type { StepView_Serialize as StepView } from '#lib/ipc/index.ts';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import StepsView from './StepsView.svelte';

function step(id: string, overrides: Partial<StepView> = {}): StepView {
  return {
    key: `toolbox/install/steps/${id}`,
    procedure: 'toolbox/install',
    procedure_title: 'Install the toolbox',
    part: 'steps',
    id,
    kind: 'car_action',
    text: `Text of ${id}`,
    detail: null,
    menu: [],
    duration: null,
    sources: [],
    ...overrides
  };
}

const steps = [
  step('a', { duration: 5, sources: ['https://example.org/guide', 'javascript:alert(1)'] }),
  step('b', { kind: 'warning', text: 'Do not turn off the ignition' }),
  step('c', { part: 'after_update', menu: ['Setup', 'Software'] }),
  step('x', { part: 'if_it_fails', text: 'Hold the power button' })
];

function setup(done: string[] = []) {
  const ontoggle = vi.fn();
  render(StepsView, { steps, done, title: 'Steps', ontoggle });
  return { ontoggle, user: userEvent.setup() };
}

describe('StepsView', () => {
  it('opens at the first step not ticked', () => {
    setup(['toolbox/install/steps/a']);
    expect(screen.getByText('Step 2 of 3')).toBeInTheDocument();
  });

  it('shows the duration and only web links as sources', () => {
    setup();
    expect(screen.getByText('About 5 min')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'example.org' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /alert/ })).not.toBeInTheDocument();
  });

  it('marks a step done when moving on with the arrow keys', async () => {
    const { user, ontoggle } = setup();
    screen.getByRole('region', { name: 'Steps' }).focus();
    await user.keyboard('{ArrowRight}');
    expect(screen.getByText('Step 2 of 3')).toBeInTheDocument();
    expect(ontoggle).toHaveBeenCalledWith('toolbox/install/steps/a', true);
    expect(screen.getByRole('article')).toHaveAccessibleName('Do not turn off the ignition');
    expect(screen.getByRole('alert')).toHaveTextContent('Do not turn off the ignition');
    await user.keyboard('{ArrowRight}');
    expect(screen.getByText('Step 3 of 3')).toBeInTheDocument();
    expect(screen.getByText('After the update')).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Menu path' })).toHaveTextContent(/Setup\s*Software/);
    // Past the last step, the last one is marked too.
    await user.keyboard('{ArrowRight}');
    expect(ontoggle).toHaveBeenCalledWith('toolbox/install/steps/c', true);
    ontoggle.mockClear();
    await user.keyboard('{ArrowLeft}');
    expect(screen.getByText('Step 2 of 3')).toBeInTheDocument();
    expect(ontoggle).not.toHaveBeenCalled();
  });

  it('leaves screen reader and system arrow shortcuts alone', async () => {
    const { user, ontoggle } = setup();
    screen.getByRole('region', { name: 'Steps' }).focus();
    await user.keyboard('{Control>}{Alt>}{ArrowRight}{/Alt}{/Control}{Meta>}{ArrowDown}{/Meta}');
    expect(screen.getByText('Step 1 of 3')).toBeInTheDocument();
    expect(ontoggle).not.toHaveBeenCalled();
  });

  it('marks steps with the buttons and finishes on the last one', async () => {
    const { user, ontoggle } = setup();
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Next' }));
    expect(screen.getByText('Step 2 of 3')).toBeInTheDocument();
    expect(ontoggle).toHaveBeenCalledWith('toolbox/install/steps/a', true);
    await user.click(screen.getByRole('button', { name: 'Next' }));
    await user.click(screen.getByRole('button', { name: 'Finish' }));
    expect(ontoggle).toHaveBeenCalledWith('toolbox/install/steps/c', true);
  });

  it('does not mark a step again or when going back', async () => {
    const { user, ontoggle } = setup(['toolbox/install/steps/a']);
    await user.click(screen.getByRole('button', { name: 'Previous' }));
    await user.click(screen.getByRole('button', { name: 'Next' }));
    expect(ontoggle).not.toHaveBeenCalled();
  });

  it('keeps advice for a failed update next to the steps, not among them', () => {
    setup();
    expect(screen.getByText('Step 1 of 3')).toBeInTheDocument();
    expect(screen.getByText('If something goes wrong')).toBeInTheDocument();
    // Once in the list on screen, once on the printed sheet.
    expect(screen.getAllByText('Hold the power button')).toHaveLength(2);
  });

  it('shows how many steps are done', () => {
    setup(['toolbox/install/steps/a', 'toolbox/install/steps/b', 'toolbox/install/steps/c']);
    expect(screen.getByRole('progressbar', { name: '3 of 3 steps done' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Finish' })).toBeDisabled();
  });
});
