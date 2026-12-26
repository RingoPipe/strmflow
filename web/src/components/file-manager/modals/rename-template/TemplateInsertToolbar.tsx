import { useEffect, useId, useRef, useState, type KeyboardEvent, type RefObject } from 'react';
import { ChevronDown, Plus } from 'lucide-react';
import type { FmRenameTemplateToken } from '../../../../types/filemanager';
import { RENAME_TEMPLATE_FIELDS } from '../renameTemplateHelpers';
import { QUICK_SEPARATORS, createFieldTokenFromMeta } from './renameTemplateBuilderHelpers';

export function TemplateInsertToolbar({
  menuTriggerRef,
  onInsertToken,
}: {
  menuTriggerRef: RefObject<HTMLButtonElement>;
  onInsertToken: (tok: FmRenameTemplateToken) => void;
}) {
  const [menuOpen, setMenuOpen] = useState(false);
  const menuContainerRef = useRef<HTMLDivElement | null>(null);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const focusFirstOnOpenRef = useRef(false);
  const menuId = useId();

  useEffect(() => {
    if (!menuOpen) return;
    if (focusFirstOnOpenRef.current) {
      focusFirstOnOpenRef.current = false;
      optionRefs.current[0]?.focus();
    }
    const handlePointerDown = (event: MouseEvent) => {
      if (
        menuContainerRef.current &&
        !(event.target instanceof Node && menuContainerRef.current.contains(event.target))
      ) {
        setMenuOpen(false);
      }
    };
    const handleKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        setMenuOpen(false);
        menuTriggerRef.current?.focus();
      }
    };
    document.addEventListener('mousedown', handlePointerDown);
    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      document.removeEventListener('mousedown', handlePointerDown);
      window.removeEventListener('keydown', handleKeyDown, true);
    };
  }, [menuOpen, menuTriggerRef]);

  const handleOptionKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const count = RENAME_TEMPLATE_FIELDS.length;
    if (count === 0) return;

    let nextIndex: number | null = null;
    if (event.key === 'ArrowRight') {
      nextIndex = (index + 1) % count;
    } else if (event.key === 'ArrowLeft') {
      nextIndex = (index - 1 + count) % count;
    } else if (event.key === 'ArrowDown') {
      nextIndex = (index + 2) % count;
    } else if (event.key === 'ArrowUp') {
      nextIndex = (index - 2 + count) % count;
    } else if (event.key === 'Home') {
      nextIndex = 0;
    } else if (event.key === 'End') {
      nextIndex = count - 1;
    } else if (event.key === 'Tab') {
      setMenuOpen(false);
      return;
    }

    if (nextIndex !== null) {
      event.preventDefault();
      optionRefs.current[nextIndex]?.focus();
    }
  };

  return (
    <div className="flex flex-wrap items-center gap-1.5 pt-2 border-t border-border-subtle">
      <div ref={menuContainerRef} className="relative">
        <button
          ref={menuTriggerRef}
          type="button"
          onClick={() => setMenuOpen((prev) => !prev)}
          onKeyDown={(event) => {
            if (event.key === 'ArrowDown' && !menuOpen) {
              event.preventDefault();
              focusFirstOnOpenRef.current = true;
              setMenuOpen(true);
            }
          }}
          aria-expanded={menuOpen}
          aria-controls={menuId}
          className="inline-flex items-center justify-center gap-1 rounded-md border border-border-default bg-surface-elevated px-2.5 py-1 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors max-lg:min-h-[44px] max-lg:min-w-[44px]"
        >
          <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          插入变量
          <ChevronDown className="h-3 w-3 opacity-70" aria-hidden="true" />
        </button>
        {menuOpen && (
          <div
            id={menuId}
            role="group"
            aria-label="可插入的变量列表"
            className="absolute left-0 top-full mt-1.5 z-30 w-[min(16rem,calc(100vw-2rem))] rounded-lg border border-border-default bg-surface-elevated p-1.5 shadow-lg grid grid-cols-2 gap-1"
          >
            {RENAME_TEMPLATE_FIELDS.map((field, idx) => (
              <button
                key={field.key}
                ref={(el) => {
                  optionRefs.current[idx] = el;
                }}
                type="button"
                onClick={() => {
                  onInsertToken(createFieldTokenFromMeta(field));
                  setMenuOpen(false);
                  menuTriggerRef.current?.focus();
                }}
                onKeyDown={(event) => handleOptionKeyDown(event, idx)}
                className="flex items-center justify-between rounded-md px-2 py-1.5 text-left text-xs text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary max-lg:min-h-[44px] max-lg:min-w-[44px]"
              >
                <span>{field.label}</span>
                {field.defaultOptional && <span className="text-[10px] text-ink-muted">可选</span>}
              </button>
            ))}
          </div>
        )}
      </div>

      <span className="h-4 w-px bg-border-default mx-0.5" aria-hidden="true" />

      {QUICK_SEPARATORS.map((sep) => (
        <button
          key={sep.value}
          type="button"
          title={`插入分隔符：${sep.title}`}
          aria-label={`插入分隔符：${sep.title}`}
          onClick={() => onInsertToken({ kind: 'text', value: sep.value })}
          className="inline-flex items-center justify-center rounded-md border border-border-default bg-surface-subtle px-2 py-1 font-mono text-xs text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors max-lg:min-h-[44px] max-lg:min-w-[44px]"
        >
          {sep.display}
        </button>
      ))}
    </div>
  );
}
