import { useRef, type KeyboardEvent } from 'react';
import { SETTINGS_SECTIONS, type SettingsSection } from './systemSettingsTypes';

export interface SystemSettingsNavProps {
  activeSection: SettingsSection;
  sectionDirty: Record<SettingsSection, boolean>;
  onSelectSection: (section: SettingsSection) => void;
}

export function SystemSettingsNav({
  activeSection,
  sectionDirty,
  onSelectSection,
}: SystemSettingsNavProps) {
  const buttonRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const handleKeyDown = (index: number, e: KeyboardEvent<HTMLButtonElement>) => {
    const count = SETTINGS_SECTIONS.length;
    let nextIndex: number | null = null;
    if (e.key === 'ArrowDown' || e.key === 'ArrowRight') {
      nextIndex = (index + 1) % count;
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowLeft') {
      nextIndex = (index - 1 + count) % count;
    } else if (e.key === 'Home') {
      nextIndex = 0;
    } else if (e.key === 'End') {
      nextIndex = count - 1;
    }
    if (nextIndex === null) return;
    e.preventDefault();
    const target = buttonRefs.current[nextIndex];
    target?.focus();
    target?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  };

  return (
    <nav
      aria-label="系统设置分组"
      className="rounded-lg border border-border-subtle bg-surface-sidebar p-1.5 flex lg:flex-col gap-1 lg:gap-0.5 overflow-x-auto lg:overflow-x-visible sf-no-scrollbar max-w-full"
    >
      {SETTINGS_SECTIONS.map((s, idx) => (
        <button
          key={s.key}
          ref={(el) => {
            buttonRefs.current[idx] = el;
          }}
          type="button"
          aria-current={activeSection === s.key ? 'page' : undefined}
          onKeyDown={(e) => handleKeyDown(idx, e)}
          onClick={(e) => {
            onSelectSection(s.key);
            e.currentTarget.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
          }}
          className={`relative shrink-0 lg:shrink lg:w-full flex items-center justify-between gap-2 text-left rounded-md px-3 py-2 min-h-[40px] lg:min-h-0 text-[13px] whitespace-nowrap transition-colors ${
            activeSection === s.key
              ? 'bg-surface-card text-ink-primary font-semibold border border-border-subtle lg:sf-row-selected shadow-card lg:shadow-none'
              : 'text-ink-muted border border-transparent hover:bg-surface-subtle hover:text-ink-primary font-medium'
          }`}
        >
          <span>{s.label}</span>
          {sectionDirty[s.key] && (
            <>
              <span
                aria-hidden="true"
                title="该分组有未保存的修改"
                className="h-2 w-2 rounded-full bg-indicator-warn ring-2 ring-indicator-warn/25 shrink-0"
              />
              <span className="sr-only">（有未保存的修改）</span>
            </>
          )}
        </button>
      ))}
    </nav>
  );
}
