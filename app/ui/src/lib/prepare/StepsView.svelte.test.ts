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
  step('c', { part: 'if_it_fails', menu: ['Setup', 'Software'] })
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

  it('moves with arrow keys and ticks with Space', async () => {
    const { user, ontoggle } = setup();
    screen.getByRole('region', { name: 'Steps' }).focus();
    await user.keyboard('{ArrowRight}');
    expect(screen.getByText('Step 2 of 3')).toBeInTheDocument();
    // Warnings are shown in an alert.
    expect(screen.getByRole('alert')).toHaveTextContent('Do not turn off the ignition');
    await user.keyboard('{ArrowRight}{ArrowRight}');
    expect(screen.getByText('Step 3 of 3')).toBeInTheDocument();
    expect(screen.getByText('If it fails')).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Menu path' })).toHaveTextContent(/Setup\s*Software/);
    await user.keyboard(' ');
    expect(ontoggle).toHaveBeenCalledWith('toolbox/install/steps/c', true);
    await user.keyboard('{ArrowLeft}');
    expect(screen.getByText('Step 2 of 3')).toBeInTheDocument();
  });

  it('moves with the buttons and ticks with the checkbox', async () => {
    const { user, ontoggle } = setup();
    await user.click(screen.getByRole('button', { name: 'Next' }));
    expect(screen.getByText('Step 2 of 3')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Previous' }));
    await user.click(screen.getByRole('checkbox', { name: 'Done' }));
    expect(ontoggle).toHaveBeenCalledWith('toolbox/install/steps/a', true);
  });

  it('shows a ticked step as ticked', () => {
    setup(['toolbox/install/steps/a', 'toolbox/install/steps/b', 'toolbox/install/steps/c']);
    expect(screen.getByRole('checkbox', { name: 'Done' })).toBeChecked();
    expect(screen.getByRole('progressbar', { name: '3 of 3 steps done' })).toBeInTheDocument();
  });
});
