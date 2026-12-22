import { useRef } from 'react';
import {
  computeCursorEdit,
  computeIndentedSelection,
  computeLineRange,
} from './studioDraftHelpers';

export interface UseTelegramStudioEditorParams {
  currentCode: string;
  setCurrentCode: (next: string) => void;
}

export function useTelegramStudioEditor(params: UseTelegramStudioEditorParams) {
  const { currentCode, setCurrentCode } = params;
  const editorRef = useRef<HTMLTextAreaElement | null>(null);
  const restoreEditorFocusRef = useRef(false);

  const applyEditAtCursor = (action: { wrap?: [string, string]; insert?: string }) => {
    const el = editorRef.current;
    const { next, cursorStart, cursorEnd } = computeCursorEdit(currentCode, el, action);
    setCurrentCode(next);
    if (el && cursorStart !== undefined && cursorEnd !== undefined) {
      window.requestAnimationFrame(() => {
        el.focus();
        el.setSelectionRange(cursorStart, cursorEnd);
      });
    }
  };

  const indentSelection = (direction: 'indent' | 'outdent') => {
    const el = editorRef.current;
    if (!el || typeof el.selectionStart !== 'number' || typeof el.selectionEnd !== 'number') return;
    const res = computeIndentedSelection(
      currentCode,
      el.selectionStart,
      el.selectionEnd,
      direction
    );
    if (!res) return;
    setCurrentCode(res.next);
    window.requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(res.nextStart, res.nextEnd);
    });
  };

  const jumpToLine = (line: number) => {
    const el = editorRef.current;
    if (!el) return;
    const [start, end] = computeLineRange(currentCode, line);
    el.focus();
    el.setSelectionRange(start, end);
  };

  return {
    editorRef,
    restoreEditorFocusRef,
    applyEditAtCursor,
    indentSelection,
    jumpToLine,
  };
}
