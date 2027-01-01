import {
  type KeyboardEvent,
  type RefObject,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from 'react';
import type { ModuleTabKey } from '../../../types/common';
import type { ThemeId, ThemeMode } from '../../../hooks/useTheme';
import { buildCommandItems, type CommandItem, filterCommandItems } from './commandItems';

export interface UseCommandPaletteStateOptions {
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

export function useCommandPaletteState({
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
}: UseCommandPaletteStateOptions) {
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

  const commands = useMemo<CommandItem[]>(
    () =>
      buildCommandItems({
        activeTab,
        theme,
        themeMode,
        approvalCount,
        onNavigate,
        onSelectTheme,
        onSelectSystemTheme,
        onOpenApprovalsModal,
      }),
    [
      activeTab,
      approvalCount,
      onNavigate,
      onOpenApprovalsModal,
      onSelectSystemTheme,
      onSelectTheme,
      theme,
      themeMode,
    ]
  );

  const filtered = useMemo(() => filterCommandItems(commands, query), [commands, query]);

  const hasResults = filtered.length > 0;
  const activeIndex = hasResults ? Math.min(selectedIndex, filtered.length - 1) : -1;
  const activeOptionId = activeIndex >= 0 ? getOptionId(activeIndex) : undefined;

  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  useEffect(() => {
    optionRefs.current.length = filtered.length;
  }, [filtered.length]);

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

  const handleQueryChange = (nextQuery: string) => {
    setQuery(nextQuery);
    setSelectedIndex(0);
  };

  const handleInputKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing || event.key === 'Process') {
      return;
    }
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      if (!filtered.length) return;
      setSelectedIndex((prev) => {
        const clamped = Math.min(prev, filtered.length - 1);
        return (clamped + 1) % filtered.length;
      });
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      if (!filtered.length) return;
      setSelectedIndex((prev) => {
        const clamped = Math.min(prev, filtered.length - 1);
        return (clamped - 1 + filtered.length) % filtered.length;
      });
    } else if (event.key === 'Enter' && activeIndex >= 0 && filtered[activeIndex]) {
      event.preventDefault();
      executeItem(filtered[activeIndex]);
    }
  };

  const handleOpenAutoFocus = (event: Event) => {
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
  };

  const handleCloseAutoFocus = (event: Event) => {
    event.preventDefault();
    const shouldSkip = skipReturnFocusRef.current;
    skipReturnFocusRef.current = false;
    const prev = previousFocusRef.current;
    previousFocusRef.current = null;
    if (shouldSkip) return;
    if (prev?.isConnected && !prev.hasAttribute('disabled')) {
      prev.focus();
      return;
    }
    returnFocusRef?.current?.focus();
  };

  const setOptionRef = (index: number) => (el: HTMLButtonElement | null) => {
    optionRefs.current[index] = el;
  };

  return {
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
  };
}
