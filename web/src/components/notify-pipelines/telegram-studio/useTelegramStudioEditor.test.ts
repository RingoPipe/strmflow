import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTelegramStudioEditor } from './useTelegramStudioEditor';

function makeTextarea(value: string, selectionStart: number, selectionEnd: number) {
  const el = document.createElement('textarea');
  el.value = value;
  document.body.appendChild(el);
  el.setSelectionRange(selectionStart, selectionEnd);
  return el;
}

describe('useTelegramStudioEditor', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    document.body.innerHTML = '';
  });

  it('applies cursor edit and restores focus/selection via requestAnimationFrame', () => {
    const rafSpy = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      cb(0);
      return 1;
    });
    const setCurrentCode = vi.fn();
    const { result } = renderHook(() =>
      useTelegramStudioEditor({ currentCode: 'hello world', setCurrentCode })
    );

    const el = makeTextarea('hello world', 0, 5);
    const focusSpy = vi.spyOn(el, 'focus');
    const selectSpy = vi.spyOn(el, 'setSelectionRange');
    result.current.editorRef.current = el;

    act(() => {
      result.current.applyEditAtCursor({ wrap: ['<b>', '</b>'] });
    });

    expect(setCurrentCode).toHaveBeenCalledWith('<b>hello</b> world');
    expect(rafSpy).toHaveBeenCalledTimes(1);
    expect(focusSpy).toHaveBeenCalledTimes(1);
    expect(selectSpy).toHaveBeenCalledWith(3, 8);
  });

  it('no-ops indentSelection and jumpToLine when editorRef is null', () => {
    const setCurrentCode = vi.fn();
    const { result } = renderHook(() =>
      useTelegramStudioEditor({ currentCode: 'line1\nline2', setCurrentCode })
    );

    act(() => {
      result.current.indentSelection('indent');
      result.current.jumpToLine(2);
    });

    expect(setCurrentCode).not.toHaveBeenCalled();
  });

  it('indents, outdents, and jumps to the target line when editorRef is attached', () => {
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      cb(0);
      return 1;
    });
    const setCurrentCode = vi.fn();
    const code = 'first\n  second\nthird';
    const { result } = renderHook(() =>
      useTelegramStudioEditor({ currentCode: code, setCurrentCode })
    );

    const el = makeTextarea(code, 6, 14);
    const focusSpy = vi.spyOn(el, 'focus');
    const selectSpy = vi.spyOn(el, 'setSelectionRange');
    result.current.editorRef.current = el;

    act(() => {
      result.current.indentSelection('outdent');
    });
    expect(setCurrentCode).toHaveBeenCalledWith('first\nsecond\nthird');

    act(() => {
      result.current.jumpToLine(3);
    });
    expect(focusSpy).toHaveBeenCalled();
    expect(selectSpy).toHaveBeenLastCalledWith(15, 20);
  });
});
