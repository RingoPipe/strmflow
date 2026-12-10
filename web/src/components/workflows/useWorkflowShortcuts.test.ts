import { renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useWorkflowShortcuts } from './useWorkflowShortcuts';

function dispatchKey(
  target: EventTarget,
  init: {
    key: string;
    ctrlKey?: boolean;
    metaKey?: boolean;
    shiftKey?: boolean;
    altKey?: boolean;
  }
) {
  const ev = new KeyboardEvent('keydown', {
    bubbles: true,
    cancelable: true,
    ...init,
  });
  target.dispatchEvent(ev);
  return ev;
}

describe('useWorkflowShortcuts', () => {
  it('triggers undo on Ctrl+Z and Cmd+Z and calls preventDefault', () => {
    const undo = vi.fn();
    const redo = vi.fn();
    renderHook(() => useWorkflowShortcuts(undo, redo));

    const ctrlZ = dispatchKey(window, { key: 'z', ctrlKey: true });
    expect(undo).toHaveBeenCalledTimes(1);
    expect(redo).not.toHaveBeenCalled();
    expect(ctrlZ.defaultPrevented).toBe(true);

    const metaZ = dispatchKey(window, { key: 'Z', metaKey: true });
    expect(undo).toHaveBeenCalledTimes(2);
    expect(metaZ.defaultPrevented).toBe(true);
  });

  it('triggers redo on Ctrl+Shift+Z, Cmd+Shift+Z, and Ctrl+Y', () => {
    const undo = vi.fn();
    const redo = vi.fn();
    renderHook(() => useWorkflowShortcuts(undo, redo));

    const ctrlShiftZ = dispatchKey(window, { key: 'z', ctrlKey: true, shiftKey: true });
    const metaShiftZ = dispatchKey(window, { key: 'Z', metaKey: true, shiftKey: true });
    const ctrlY = dispatchKey(window, { key: 'y', ctrlKey: true });

    expect(redo).toHaveBeenCalledTimes(3);
    expect(undo).not.toHaveBeenCalled();
    expect(ctrlShiftZ.defaultPrevented).toBe(true);
    expect(metaShiftZ.defaultPrevented).toBe(true);
    expect(ctrlY.defaultPrevented).toBe(true);
  });

  it('ignores Meta+Y, Alt-modified shortcuts, and unmodified keys', () => {
    const undo = vi.fn();
    const redo = vi.fn();
    renderHook(() => useWorkflowShortcuts(undo, redo));

    dispatchKey(window, { key: 'y', metaKey: true });
    dispatchKey(window, { key: 'z', ctrlKey: true, altKey: true });
    dispatchKey(window, { key: 'z' });
    dispatchKey(window, { key: 'y' });

    expect(undo).not.toHaveBeenCalled();
    expect(redo).not.toHaveBeenCalled();
  });

  it('ignores shortcuts originating from input, textarea, select, and contentEditable elements', () => {
    const undo = vi.fn();
    const redo = vi.fn();
    renderHook(() => useWorkflowShortcuts(undo, redo));

    const input = document.createElement('input');
    const textarea = document.createElement('textarea');
    const select = document.createElement('select');
    const editableDiv = document.createElement('div');
    Object.defineProperty(editableDiv, 'isContentEditable', { value: true });

    document.body.append(input, textarea, select, editableDiv);
    try {
      dispatchKey(input, { key: 'z', ctrlKey: true });
      dispatchKey(textarea, { key: 'z', ctrlKey: true, shiftKey: true });
      dispatchKey(select, { key: 'y', ctrlKey: true });
      dispatchKey(editableDiv, { key: 'z', metaKey: true });

      expect(undo).not.toHaveBeenCalled();
      expect(redo).not.toHaveBeenCalled();
    } finally {
      input.remove();
      textarea.remove();
      select.remove();
      editableDiv.remove();
    }
  });

  it('removes the window keydown listener on unmount', () => {
    const undo = vi.fn();
    const redo = vi.fn();
    const { unmount } = renderHook(() => useWorkflowShortcuts(undo, redo));

    unmount();
    dispatchKey(window, { key: 'z', ctrlKey: true });
    dispatchKey(window, { key: 'y', ctrlKey: true });

    expect(undo).not.toHaveBeenCalled();
    expect(redo).not.toHaveBeenCalled();
  });
});
