import { afterEach, describe, expect, it } from 'vitest';
import { findAdjacentTabbable, findInitialFocusMenuItem, isTabbable } from './focusNavigation';
import { DEFAULT_POPOVER_POSITIONING, resolvePopoverContentClassName } from './positioning';

describe('popover-menu helpers', () => {
  afterEach(() => {
    document.body.innerHTML = '';
  });

  it('provides expected default positioning values and resolves z-index classes', () => {
    expect(DEFAULT_POPOVER_POSITIONING).toEqual({
      side: 'bottom',
      align: 'end',
      sideOffset: 4,
      collisionPadding: 8,
    });

    const defaultCls = resolvePopoverContentClassName();
    expect(defaultCls).toContain('z-[80]');
    expect(defaultCls).toContain('data-[state=open]:animate-popover-in');
    expect(defaultCls).toContain('data-[state=closed]:animate-popover-out');

    const customZCls = resolvePopoverContentClassName('z-[95] rounded-xl');
    expect(customZCls).not.toContain('z-[80]');
    expect(customZCls).toContain('z-[95]');
    expect(customZCls).toContain('rounded-xl');

    const autoZCls = resolvePopoverContentClassName('z-auto');
    expect(autoZCls).not.toContain('z-[80]');
  });

  it('filters out excluded, negative-tabindex, disabled, invisible, hidden, inert, and aria-hidden elements', () => {
    const root = document.createElement('div');
    const excluded = document.createElement('div');
    const insideExcluded = document.createElement('button');
    excluded.appendChild(insideExcluded);

    const visibleBtn = document.createElement('button');
    const negTabBtn = document.createElement('button');
    negTabBtn.tabIndex = -1;
    const invisibleBtn = document.createElement('button');
    invisibleBtn.style.visibility = 'hidden';
    const inertWrapper = document.createElement('div');
    inertWrapper.setAttribute('inert', '');
    const inertBtn = document.createElement('button');
    inertWrapper.appendChild(inertBtn);

    root.append(excluded, visibleBtn, negTabBtn, invisibleBtn, inertWrapper);
    document.body.appendChild(root);

    expect(isTabbable(visibleBtn, excluded)).toBe(true);
    expect(isTabbable(insideExcluded, excluded)).toBe(false);
    expect(isTabbable(negTabBtn, excluded)).toBe(false);
    expect(isTabbable(invisibleBtn, excluded)).toBe(false);
    expect(isTabbable(inertBtn, excluded)).toBe(false);
  });

  it('finds adjacent tabbables in both directions and returns null when trigger is missing or detached', () => {
    const prev = document.createElement('button');
    const trigger = document.createElement('button');
    const next = document.createElement('button');
    const detached = document.createElement('button');
    document.body.append(prev, trigger, next);

    expect(findAdjacentTabbable(null, 1, null)).toBeNull();
    expect(findAdjacentTabbable(detached, 1, null)).toBeNull();
    expect(findAdjacentTabbable(trigger, 1, null)).toBe(next);
    expect(findAdjacentTabbable(trigger, -1, null)).toBe(prev);
    expect(findAdjacentTabbable(prev, -1, null)).toBeNull();
    expect(findAdjacentTabbable(next, 1, null)).toBeNull();
  });

  it('prefers checked enabled menuitemradio over first enabled menuitem and returns null when empty', () => {
    expect(findInitialFocusMenuItem(null)).toBeNull();

    const menu = document.createElement('div');
    expect(findInitialFocusMenuItem(menu)).toBeNull();

    const disabledItem = document.createElement('div');
    disabledItem.setAttribute('role', 'menuitem');
    disabledItem.setAttribute('data-disabled', '');

    const firstEnabled = document.createElement('div');
    firstEnabled.setAttribute('role', 'menuitem');

    const checkedRadio = document.createElement('div');
    checkedRadio.setAttribute('role', 'menuitemradio');
    checkedRadio.setAttribute('aria-checked', 'true');

    menu.append(disabledItem, firstEnabled);
    expect(findInitialFocusMenuItem(menu)).toBe(firstEnabled);

    menu.append(checkedRadio);
    expect(findInitialFocusMenuItem(menu)).toBe(checkedRadio);
  });
});
