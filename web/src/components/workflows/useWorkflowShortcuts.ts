import { useEffect } from 'react';
import { isEditableElement } from './workflowEditorHelpers';

/**
 * Registers global Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z, and Ctrl+Y undo/redo shortcuts
 * while ignoring keystrokes originating from editable form elements.
 */
export function useWorkflowShortcuts(undo: () => void, redo: () => void) {
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      if (isEditableElement(e.target)) return;
      const key = e.key.toLowerCase();
      if (key === 'z') {
        e.preventDefault();
        if (e.shiftKey) {
          redo();
        } else {
          undo();
        }
      } else if (key === 'y' && e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        redo();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, [undo, redo]);
}
