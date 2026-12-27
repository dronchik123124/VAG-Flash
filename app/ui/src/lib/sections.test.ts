import { describe, expect, it } from 'vitest';
import { mainSections, shortcutSection } from './sections.ts';

const key = (init: KeyboardEventInit) => init as KeyboardEvent;

describe('section shortcuts', () => {
  it('maps Cmd+digit on macOS and Ctrl+digit elsewhere to the menu', () => {
    const at = (init: KeyboardEventInit, isMac: boolean, startHidden = false) =>
      shortcutSection(key(init), isMac, startHidden)?.route;
    expect(at({ key: '1', metaKey: true }, true)).toBe('/(app)/start');
    expect(at({ key: '2', ctrlKey: true }, false)).toBe('/(app)/garage');
    expect(at({ key: '8', ctrlKey: true }, false)).toBe('/(app)/settings');
    expect(at({ key: '9', ctrlKey: true }, false)).toBeUndefined();
  });

  it('closes the gap when the introduction is skipped', () => {
    expect(mainSections(true).map((s) => s.route)).not.toContain('/(app)/start');
    expect(shortcutSection(key({ key: '1', metaKey: true }), true, true)?.route).toBe(
      '/(app)/garage'
    );
    expect(shortcutSection(key({ key: '7', metaKey: true }), true, true)?.route).toBe(
      '/(app)/settings'
    );
  });

  it('ignores other modifiers and keys', () => {
    const at = (init: KeyboardEventInit, isMac: boolean) =>
      shortcutSection(key(init), isMac, false);
    expect(at({ key: '1', ctrlKey: true }, true)).toBeUndefined();
    expect(at({ key: '1', metaKey: true }, false)).toBeUndefined();
    expect(at({ key: '0', ctrlKey: true }, false)).toBeUndefined();
    expect(at({ key: '2', ctrlKey: true, shiftKey: true }, false)).toBeUndefined();
    expect(at({ key: '2' }, false)).toBeUndefined();
  });
});
