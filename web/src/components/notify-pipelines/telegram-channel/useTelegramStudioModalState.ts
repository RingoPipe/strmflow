import { useCallback, useRef, useState } from 'react';
import type { TelegramSavedTemplate } from '../../../types/config';

export function useTelegramStudioModalState() {
  const [studioOpen, setStudioOpen] = useState(false);
  const [studioStartBlank, setStudioStartBlank] = useState(false);
  const [editingTemplate, setEditingTemplate] = useState<TelegramSavedTemplate | null>(null);
  const studioTriggerRef = useRef<HTMLElement | null>(null);

  const openStudio = useCallback((tpl: TelegramSavedTemplate | null, blank = false) => {
    const active = typeof document !== 'undefined' ? document.activeElement : null;
    studioTriggerRef.current =
      active instanceof HTMLElement && active !== document.body ? active : null;
    setEditingTemplate(tpl);
    setStudioStartBlank(blank);
    setStudioOpen(true);
  }, []);

  const closeStudio = useCallback(() => {
    const target = studioTriggerRef.current;
    studioTriggerRef.current = null;
    setStudioOpen(false);
    setEditingTemplate(null);
    setStudioStartBlank(false);
    if (target?.isConnected) {
      queueMicrotask(() => {
        if (
          target.isConnected &&
          (!document.activeElement || document.activeElement === document.body)
        ) {
          target.focus();
        }
      });
    }
  }, []);

  return {
    studioOpen,
    studioStartBlank,
    editingTemplate,
    openStudio,
    closeStudio,
  };
}
