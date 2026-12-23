import { Monitor, Palette, ShieldAlert } from 'lucide-react';
import { MetaTag } from '../../ui/PrecisionPrimitives';
import type { CommandItem } from './commandItems';

export interface CommandPaletteOptionProps {
  item: CommandItem;
  optionId: string;
  isSelected: boolean;
  optionRef: (el: HTMLButtonElement | null) => void;
  onMouseEnter: () => void;
  onClick: () => void;
}

function CommandOptionIcon({ itemId }: { itemId: string }) {
  if (itemId === 'theme:system') {
    return <Monitor className="h-3.5 w-3.5 shrink-0 text-ink-muted" aria-hidden="true" />;
  }
  if (itemId.startsWith('theme:')) {
    return <Palette className="h-3.5 w-3.5 shrink-0 text-ink-muted" aria-hidden="true" />;
  }
  if (itemId.startsWith('action:')) {
    return <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-ink-warning" aria-hidden="true" />;
  }
  return null;
}

export function CommandPaletteOption({
  item,
  optionId,
  isSelected,
  optionRef,
  onMouseEnter,
  onClick,
}: CommandPaletteOptionProps) {
  return (
    <button
      ref={optionRef}
      id={optionId}
      type="button"
      role="option"
      tabIndex={-1}
      aria-selected={isSelected}
      onMouseEnter={onMouseEnter}
      onClick={onClick}
      className={`w-full flex items-center justify-between gap-2 rounded-lg px-2.5 min-h-[44px] lg:min-h-0 py-2 text-left text-[13px] transition-colors duration-100 ${
        isSelected
          ? 'bg-surface-subtle text-ink-primary'
          : 'text-ink-secondary hover:bg-surface-subtle/60 hover:text-ink-primary'
      }`}
    >
      <span className="flex items-center gap-2 min-w-0">
        <CommandOptionIcon itemId={item.id} />
        <MetaTag>{item.group}</MetaTag>
        <span className="truncate font-medium">{item.label}</span>
      </span>
      {item.badge && (
        <span className="font-mono text-[11px] text-ink-success shrink-0">{item.badge}</span>
      )}
    </button>
  );
}
