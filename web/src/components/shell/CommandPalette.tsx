import { type RefObject, useEffect, useId, useMemo, useRef, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { Monitor, Palette, Search, ShieldAlert } from 'lucide-react';
import type { ModuleTabKey } from '../../types';
import { THEME_PRESETS, type ThemeId, type ThemeMode } from '../../hooks/useTheme';
import { MetaTag } from '../ui/PrecisionPrimitives';
import { buildNavGroups } from './navConfig';

interface CommandItem {
  id: string;
  group: string;
  label: string;
  keywords: string;
  badge?: string;
  run: () => void;
}

export interface CommandPaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  activeTab: ModuleTabKey;
  theme: ThemeId;
  themeMode?: ThemeMode;
  approvalCount: number;
  onNavigate: (tab: ModuleTabKey) => void;
  onSelectTheme: (theme: ThemeId) => void;
  onSelectSystemTheme?: () => void;
  onOpenApprovalsModal: () => void;
  returnFocusRef?: RefObject<HTMLButtonElement>;
}

export function CommandPalette({
  open,
  onOpenChange,
  activeTab,
  theme,
  themeMode,
  approvalCount,
  onNavigate,
  onSelectTheme,
  onSelectSystemTheme,
  onOpenApprovalsModal,
  returnFocusRef,
}: CommandPaletteProps) {
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const skipReturnFocusRef = useRef(false);
  const paletteId = useId();
  const listboxId = `${paletteId}-listbox`;
  const getOptionId = (index: number) => `${paletteId}-option-${index}`;

  useEffect(() => {
    if (open) {
      setQuery('');
      setSelectedIndex(0);
      skipReturnFocusRef.current = false;
    }
  }, [open]);

  const commands = useMemo<CommandItem[]>(() => {
    const groups = buildNavGroups({ accounts: 0, drives: 0, tasks: 0, approvals: approvalCount });
    const navCommands: CommandItem[] = groups.flatMap((grp) =>
      grp.items.map((item) => ({
        id: `nav:${item.key}`,
        group: grp.group,
        label: item.label,
        keywords: `${grp.group} ${item.label} ${item.key}`.toLowerCase(),
        badge: item.key === activeTab ? '当前' : undefined,
        run: () => onNavigate(item.key),
      }))
    );

    const systemThemeCommands: CommandItem[] = onSelectSystemTheme
      ? [
          {
            id: 'theme:system',
            group: '主题配色',
            label: '切换主题：跟随系统（自动日间/夜间）',
            keywords: '主题 theme 跟随系统 自动 system auto 日间 夜间',
            badge: themeMode === 'system' ? '使用中' : undefined,
            run: onSelectSystemTheme,
          },
        ]
      : [];

    const themeCommands: CommandItem[] = [
      ...systemThemeCommands,
      ...THEME_PRESETS.map((preset) => ({
        id: `theme:${preset.id}`,
        group: '主题配色',
        label: `切换主题：${preset.name}`,
        keywords:
          `主题 theme ${preset.name} ${preset.id} ${preset.isDark ? '暗色 dark' : '浅色 light'}`.toLowerCase(),
        badge: themeMode !== 'system' && preset.id === theme ? '使用中' : undefined,
        run: () => onSelectTheme(preset.id),
      })),
    ];

    const quickCommands: CommandItem[] =
      approvalCount > 0
        ? [
            {
              id: 'action:approvals',
              group: '快捷处理',
              label: `查看防炸库熔断审批 (${approvalCount})`,
              keywords: '熔断 审批 删除 approval',
              run: onOpenApprovalsModal,
            },
          ]
        : [];

    return [...navCommands, ...quickCommands, ...themeCommands];
  }, [
    activeTab,
    approvalCount,
    onNavigate,
    onOpenApprovalsModal,
    onSelectSystemTheme,
    onSelectTheme,
    theme,
    themeMode,
  ]);

  const filtered = useMemo(() => {
    const kw = query.trim().toLowerCase();
    if (!kw) return commands;
    return commands.filter(
      (item) => item.label.toLowerCase().includes(kw) || item.keywords.includes(kw)
    );
  }, [commands, query]);

  const hasResults = filtered.length > 0;
  const activeIndex = hasResults ? Math.min(selectedIndex, filtered.length - 1) : -1;
  const activeOptionId = activeIndex >= 0 ? getOptionId(activeIndex) : undefined;

  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  useEffect(() => {
    if (!open || activeIndex < 0) return;
    optionRefs.current[activeIndex]?.scrollIntoView?.({ block: 'nearest' });
  }, [activeIndex, open]);

  const executeItem = (item: CommandItem) => {
    // Skip returning focus to the palette trigger when opening another modal.
    skipReturnFocusRef.current = item.id === 'action:approvals';
    onOpenChange(false);
    item.run();
  };

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 bg-black/45 backdrop-blur-[3px] data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out" />
        <div className="fixed inset-0 z-50 flex items-start justify-center pointer-events-none px-3 pt-[max(3.5rem,calc(10dvh+env(safe-area-inset-top,0px)))]">
          <Dialog.Content
            aria-describedby={undefined}
            onOpenAutoFocus={(event) => {
              const active = document.activeElement;
              if (
                active instanceof HTMLElement &&
                active !== document.body &&
                !(event.currentTarget instanceof Node && event.currentTarget.contains(active))
              ) {
                previousFocusRef.current = active;
              } else {
                previousFocusRef.current = null;
              }
              event.preventDefault();
              inputRef.current?.focus();
            }}
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              const shouldSkip = skipReturnFocusRef.current;
              skipReturnFocusRef.current = false;
              const prev = previousFocusRef.current;
              previousFocusRef.current = null;
              if (shouldSkip) return;
              if (prev?.isConnected) {
                prev.focus();
                return;
              }
              returnFocusRef?.current?.focus();
            }}
            className="pointer-events-auto w-full max-w-[520px] rounded-2xl border border-border-default surface-elevated shadow-modal overflow-hidden focus:outline-none data-[state=open]:animate-modal-content-in data-[state=closed]:animate-modal-content-out"
          >
            <Dialog.Title className="sr-only">全局命令面板</Dialog.Title>
            <div className="flex items-center gap-2.5 border-b border-border-subtle px-4 py-3">
              <Search className="h-4 w-4 shrink-0 text-ink-muted" aria-hidden="true" />
              <input
                ref={inputRef}
                type="text"
                role="combobox"
                aria-autocomplete="list"
                aria-expanded={hasResults}
                aria-controls={hasResults ? listboxId : undefined}
                aria-activedescendant={activeOptionId}
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setSelectedIndex(0);
                }}
                onKeyDown={(e) => {
                  if (e.key === 'ArrowDown') {
                    e.preventDefault();
                    setSelectedIndex((prev) =>
                      filtered.length ? (prev + 1) % filtered.length : 0
                    );
                  } else if (e.key === 'ArrowUp') {
                    e.preventDefault();
                    setSelectedIndex((prev) =>
                      filtered.length ? (prev - 1 + filtered.length) % filtered.length : 0
                    );
                  } else if (e.key === 'Enter' && activeIndex >= 0 && filtered[activeIndex]) {
                    e.preventDefault();
                    executeItem(filtered[activeIndex]);
                  }
                }}
                placeholder="搜索模块、切换主题或快捷操作..."
                aria-label="搜索命令"
                className="w-full bg-transparent text-[13.5px] max-lg:text-base text-ink-primary placeholder:text-ink-subtle focus:outline-none"
              />
              <kbd className="sf-kbd shrink-0">ESC</kbd>
            </div>

            <div className="max-h-[min(340px,55dvh)] overflow-y-auto p-1.5">
              {hasResults && (
                <div
                  id={listboxId}
                  role="listbox"
                  aria-label="命令结果列表"
                  className="space-y-0.5"
                >
                  {filtered.map((item, idx) => {
                    const isSelected = idx === activeIndex;
                    return (
                      <button
                        key={item.id}
                        ref={(el) => {
                          optionRefs.current[idx] = el;
                        }}
                        id={getOptionId(idx)}
                        type="button"
                        role="option"
                        tabIndex={-1}
                        aria-selected={isSelected}
                        onMouseEnter={() => setSelectedIndex(idx)}
                        onClick={() => executeItem(item)}
                        className={`w-full flex items-center justify-between gap-2 rounded-lg px-2.5 min-h-[44px] lg:min-h-0 py-2 text-left text-[13px] transition-colors duration-100 ${
                          isSelected
                            ? 'bg-surface-subtle text-ink-primary'
                            : 'text-ink-secondary hover:bg-surface-subtle/60 hover:text-ink-primary'
                        }`}
                      >
                        <span className="flex items-center gap-2 min-w-0">
                          {item.id === 'theme:system' ? (
                            <Monitor
                              className="h-3.5 w-3.5 shrink-0 text-ink-muted"
                              aria-hidden="true"
                            />
                          ) : item.id.startsWith('theme:') ? (
                            <Palette
                              className="h-3.5 w-3.5 shrink-0 text-ink-muted"
                              aria-hidden="true"
                            />
                          ) : item.id.startsWith('action:') ? (
                            <ShieldAlert
                              className="h-3.5 w-3.5 shrink-0 text-ink-warning"
                              aria-hidden="true"
                            />
                          ) : null}
                          <MetaTag>{item.group}</MetaTag>
                          <span className="truncate font-medium">{item.label}</span>
                        </span>
                        {item.badge && (
                          <span className="font-mono text-[11px] text-ink-success shrink-0">
                            {item.badge}
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              )}
              <div
                role="status"
                aria-live="polite"
                aria-atomic="true"
                className={hasResults ? 'sr-only' : 'py-8 text-center text-xs text-ink-muted'}
              >
                {hasResults ? '' : '未找到匹配的模块或命令'}
              </div>
            </div>
          </Dialog.Content>
        </div>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
