import type { RefObject } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { Search } from 'lucide-react';
import type { ModuleTabKey } from '../../types/common';
import type { ThemeId, ThemeMode } from '../../hooks/useTheme';
import { CommandPaletteOption } from './command-palette/CommandPaletteOption';
import { useCommandPaletteState } from './command-palette/useCommandPaletteState';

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
  const {
    query,
    inputRef,
    listboxId,
    getOptionId,
    filtered,
    hasResults,
    activeIndex,
    activeOptionId,
    setSelectedIndex,
    setOptionRef,
    executeItem,
    handleQueryChange,
    handleInputKeyDown,
    handleOpenAutoFocus,
    handleCloseAutoFocus,
  } = useCommandPaletteState({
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
  });

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 bg-surface-scrim/45 dark:bg-surface-scrim/65 backdrop-blur-[3px] data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out" />
        <div className="fixed inset-0 z-50 flex items-start justify-center pointer-events-none px-3 sf-palette-pt">
          <Dialog.Content
            aria-describedby={undefined}
            onOpenAutoFocus={handleOpenAutoFocus}
            onCloseAutoFocus={handleCloseAutoFocus}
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
                onChange={(e) => handleQueryChange(e.target.value)}
                onKeyDown={handleInputKeyDown}
                placeholder="搜索模块、切换主题或快捷操作..."
                aria-label="搜索命令"
                className="w-full bg-transparent text-[13.5px] max-lg:text-base text-ink-primary placeholder:text-ink-subtle focus:outline-none"
              />
              <kbd aria-hidden="true" className="sf-kbd shrink-0">
                ESC
              </kbd>
            </div>

            <div className="sf-palette-list-max-h overflow-y-auto p-1.5">
              {hasResults && (
                <div
                  id={listboxId}
                  role="listbox"
                  aria-label="命令结果列表"
                  className="space-y-0.5"
                >
                  {filtered.map((item, idx) => (
                    <CommandPaletteOption
                      key={item.id}
                      item={item}
                      optionId={getOptionId(idx)}
                      isSelected={idx === activeIndex}
                      optionRef={setOptionRef(idx)}
                      onMouseEnter={() => setSelectedIndex(idx)}
                      onClick={() => executeItem(item)}
                    />
                  ))}
                </div>
              )}
              <div
                role="status"
                aria-live="polite"
                aria-atomic="true"
                className={hasResults ? 'sr-only' : 'py-8 text-center text-xs text-ink-muted'}
              >
                {hasResults
                  ? query.trim()
                    ? `已找到 ${filtered.length} 个匹配命令`
                    : ''
                  : '未找到匹配的模块或命令'}
              </div>
            </div>
          </Dialog.Content>
        </div>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
