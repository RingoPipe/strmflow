import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { Plus, Search } from 'lucide-react';
import { btnSecondaryCls } from '../UiPrimitives';
import { WORKFLOW_NODE_CATALOG } from './canvas/nodeCatalog';

const CATEGORIES = ['trigger', 'control', 'core', 'ext'] as const;

export function AddNodePopover({ onAddNode }: { onAddNode: (kind: string) => void }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [alignLeft, setAlignLeft] = useState(false);

  const menuId = useId();
  const wrapperRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const searchRef = useRef<HTMLInputElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);

  const closeAndReturnFocus = useCallback((returnFocus = false) => {
    setOpen(false);
    setQuery('');
    if (returnFocus) {
      requestAnimationFrame(() => {
        triggerRef.current?.focus();
      });
    }
  }, []);

  const filteredGroups = useMemo(() => {
    const q = query.trim().toLowerCase();
    return CATEGORIES.map((cat) => {
      const items = WORKFLOW_NODE_CATALOG.filter(
        (m) =>
          m.category === cat &&
          (!q ||
            m.label.toLowerCase().includes(q) ||
            m.kind.toLowerCase().includes(q) ||
            m.categoryLabel.toLowerCase().includes(q))
      );
      return {
        category: cat,
        label: items[0]?.categoryLabel || '',
        items,
      };
    }).filter((g) => g.items.length > 0);
  }, [query]);

  // Adjust horizontal alignment to keep popover within viewport bounds
  useEffect(() => {
    if (!open) return;
    const rect = triggerRef.current?.getBoundingClientRect();
    if (rect) {
      const menuW = 320;
      setAlignLeft(rect.right - menuW < 8);
    }
    requestAnimationFrame(() => {
      searchRef.current?.focus();
    });
  }, [open]);

  // Outside click, Escape, and focus-outside (Tab) dismissal
  useEffect(() => {
    if (!open) return;
    const handlePointerDown = (e: PointerEvent) => {
      if (wrapperRef.current && !wrapperRef.current.contains(e.target as Node)) {
        closeAndReturnFocus(false);
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        closeAndReturnFocus(true);
      }
    };
    const handleFocusIn = (e: FocusEvent) => {
      if (wrapperRef.current && !wrapperRef.current.contains(e.target as Node)) {
        closeAndReturnFocus(false);
      }
    };
    document.addEventListener('pointerdown', handlePointerDown);
    document.addEventListener('keydown', handleKeyDown);
    document.addEventListener('focusin', handleFocusIn);
    return () => {
      document.removeEventListener('pointerdown', handlePointerDown);
      document.removeEventListener('keydown', handleKeyDown);
      document.removeEventListener('focusin', handleFocusIn);
    };
  }, [open, closeAndReturnFocus]);

  const getMenuItems = () =>
    Array.from(popoverRef.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') || []);

  const gridRows = useMemo(() => {
    const rows: number[][] = [];
    let offset = 0;
    for (const group of filteredGroups) {
      for (let i = 0; i < group.items.length; i += 2) {
        const row = [offset + i];
        if (i + 1 < group.items.length) {
          row.push(offset + i + 1);
        }
        rows.push(row);
      }
      offset += group.items.length;
    }
    return rows;
  }, [filteredGroups]);

  const findRowCol = (flatIdx: number): { rowIdx: number; colIdx: number } | null => {
    for (let r = 0; r < gridRows.length; r++) {
      const c = gridRows[r].indexOf(flatIdx);
      if (c !== -1) return { rowIdx: r, colIdx: c };
    }
    return null;
  };

  const handleMenuKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const items = getMenuItems();
    if (items.length === 0) return;

    const currentIdx = items.indexOf(document.activeElement as HTMLButtonElement);

    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (document.activeElement === searchRef.current || currentIdx < 0) {
        items[0]?.focus();
      } else {
        const pos = findRowCol(currentIdx);
        if (!pos) {
          items[0]?.focus();
          return;
        }
        const nextRow = gridRows[(pos.rowIdx + 1) % gridRows.length];
        const nextIdx = nextRow[Math.min(pos.colIdx, nextRow.length - 1)];
        items[nextIdx]?.focus();
      }
    } else if (e.key === 'ArrowUp') {
      if (document.activeElement === searchRef.current) return;
      e.preventDefault();
      const pos = findRowCol(currentIdx);
      if (!pos || pos.rowIdx === 0) {
        searchRef.current?.focus();
      } else {
        const prevRow = gridRows[pos.rowIdx - 1];
        const prevIdx = prevRow[Math.min(pos.colIdx, prevRow.length - 1)];
        items[prevIdx]?.focus();
      }
    } else if (e.key === 'ArrowRight' && document.activeElement !== searchRef.current) {
      e.preventDefault();
      const nextIdx = currentIdx < 0 ? 0 : (currentIdx + 1) % items.length;
      items[nextIdx]?.focus();
    } else if (e.key === 'ArrowLeft' && document.activeElement !== searchRef.current) {
      e.preventDefault();
      const prevIdx = currentIdx <= 0 ? items.length - 1 : currentIdx - 1;
      items[prevIdx]?.focus();
    } else if (e.key === 'Home' && document.activeElement !== searchRef.current) {
      e.preventDefault();
      items[0]?.focus();
    } else if (e.key === 'End' && document.activeElement !== searchRef.current) {
      e.preventDefault();
      items[items.length - 1]?.focus();
    }
  };

  return (
    <div
      ref={wrapperRef}
      className="relative"
      onBlur={(e) => {
        if (!open) return;
        const nextFocused = e.relatedTarget as Node | null;
        if (nextFocused && !wrapperRef.current?.contains(nextFocused)) {
          closeAndReturnFocus(false);
        }
      }}
    >
      <button
        ref={triggerRef}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((v) => !v)}
        className={
          open
            ? `${btnSecondaryCls} !border-blue-400 !bg-blue-50 !text-blue-700 ring-2 ring-blue-100 dark:!border-blue-500 dark:!bg-blue-950/60 dark:!text-blue-200 dark:ring-blue-900/50`
            : btnSecondaryCls
        }
      >
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加节点
      </button>

      {open && (
        <div
          ref={popoverRef}
          onKeyDown={handleMenuKeyDown}
          className={`absolute top-full mt-1.5 z-40 w-[308px] max-w-[calc(100vw-1rem)] max-h-[70vh] overflow-y-auto rounded-xl border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-3 shadow-xl ring-1 ring-slate-900/5 dark:ring-white/10 space-y-2.5 ${
            alignLeft ? 'left-0' : 'right-0'
          }`}
        >
          <div className="relative">
            <Search
              aria-hidden="true"
              className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-ink-muted"
            />
            <input
              ref={searchRef}
              type="text"
              aria-label="搜索节点"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="搜索节点..."
              className="w-full rounded-lg border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800/80 py-1.5 pl-8 pr-11 text-xs text-slate-700 dark:text-zinc-200 placeholder:text-ink-muted focus:border-blue-400 focus:bg-white dark:focus:bg-zinc-900 focus:outline-none focus:ring-1 focus:ring-blue-400"
            />
            <kbd className="pointer-events-none absolute right-2 top-1.5 rounded border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-1.5 py-0.5 text-[10px] font-medium text-ink-muted">
              Esc
            </kbd>
          </div>

          <div id={menuId} role="menu" aria-label="添加节点菜单" className="space-y-2.5">
            {filteredGroups.length === 0 ? (
              <div className="py-4 text-center text-xs text-ink-muted">未找到匹配的节点</div>
            ) : (
              filteredGroups.map((group) => (
                <div key={group.category} role="group" aria-label={group.label}>
                  <div className="px-1 mb-1.5 text-[11px] font-medium text-ink-muted">
                    {group.label}
                  </div>
                  <div className="grid grid-cols-2 gap-1.5">
                    {group.items.map((m) => {
                      const Icon = m.icon;
                      return (
                        <button
                          key={m.kind}
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            onAddNode(m.kind);
                            closeAndReturnFocus(true);
                          }}
                          className="flex items-center gap-1.5 rounded-lg border border-slate-200/90 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-2 py-1.5 text-left text-xs hover:border-blue-400 hover:bg-blue-50/50 dark:hover:bg-blue-950/40 focus:outline-none focus-visible:border-blue-500 focus-visible:bg-blue-50/60 dark:focus-visible:bg-blue-950/50 focus-visible:ring-2 focus-visible:ring-blue-400/50"
                        >
                          <span
                            className={`inline-flex h-5 w-5 shrink-0 items-center justify-center rounded ${m.badgeCls}`}
                          >
                            <Icon className="h-3 w-3" aria-hidden="true" />
                          </span>
                          <span className="truncate text-[11px] font-medium text-slate-800 dark:text-zinc-200">
                            {m.label}
                          </span>
                        </button>
                      );
                    })}
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </div>
  );
}
