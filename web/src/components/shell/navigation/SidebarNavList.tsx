import { type KeyboardEvent, memo, useCallback, useMemo } from 'react';
import type { ModuleTabKey } from '../../../types/common';
import type { NavGroup } from '../navConfig';
import { useNavPillRect } from './useNavPillRect';

export interface SidebarNavListProps {
  scope: 'desktop' | 'mobile';
  navGroupIdBase: string;
  navGroups: NavGroup[];
  activeTab: ModuleTabKey;
  hasUnsavedChanges?: boolean;
  onNavigate: (tab: ModuleTabKey) => void;
  onSelectTab?: () => void;
}

export const SidebarNavList = memo(function SidebarNavList({
  scope,
  navGroupIdBase,
  navGroups,
  activeTab,
  hasUnsavedChanges = false,
  onNavigate,
  onSelectTab,
}: SidebarNavListProps) {
  const { navRef, itemRefs, pillRect } = useNavPillRect(activeTab, navGroups);
  const flatKeys = useMemo(
    () => navGroups.flatMap((grp) => grp.items.map((item) => item.key)),
    [navGroups]
  );

  const handleItemKeyDown = useCallback(
    (currentKey: ModuleTabKey, event: KeyboardEvent<HTMLButtonElement>) => {
      if (flatKeys.length <= 1) return;
      const currentIdx = flatKeys.indexOf(currentKey);
      if (currentIdx < 0) return;

      let nextIdx: number | null = null;
      if (event.key === 'ArrowDown') {
        nextIdx = (currentIdx + 1) % flatKeys.length;
      } else if (event.key === 'ArrowUp') {
        nextIdx = (currentIdx - 1 + flatKeys.length) % flatKeys.length;
      } else if (event.key === 'Home') {
        nextIdx = 0;
      } else if (event.key === 'End') {
        nextIdx = flatKeys.length - 1;
      }
      if (nextIdx === null) return;

      event.preventDefault();
      itemRefs.current[flatKeys[nextIdx]]?.focus();
    },
    [flatKeys, itemRefs]
  );

  return (
    <nav
      ref={navRef}
      aria-label="主导航"
      className="relative flex-1 min-h-0 overflow-y-auto sf-no-scrollbar px-2.5 py-3.5 flex flex-col gap-5"
    >
      {navGroups.map((grp, grpIdx) => {
        const groupLabelId = `${navGroupIdBase}-${scope}-group-${grpIdx}`;
        return (
          <div key={grp.group} role="group" aria-labelledby={groupLabelId}>
            <div
              id={groupLabelId}
              className="px-2.5 mb-1.5 text-[11px] font-medium tracking-wide text-ink-muted"
            >
              {grp.group}
            </div>
            <ul className="space-y-0.5">
              {grp.items.map((item) => {
                const Icon = item.icon;
                const active = activeTab === item.key;
                return (
                  <li key={item.key}>
                    <button
                      ref={(el) => {
                        itemRefs.current[item.key] = el;
                      }}
                      type="button"
                      aria-current={active ? 'page' : undefined}
                      onKeyDown={(event) => handleItemKeyDown(item.key, event)}
                      onClick={() => {
                        onNavigate(item.key);
                        onSelectTab?.();
                      }}
                      className={`group relative z-10 w-full flex items-center justify-between rounded-lg px-2.5 min-h-[44px] lg:min-h-0 py-2.5 lg:py-[7px] text-[13px] leading-snug transition-[color,background-color,transform] duration-150 active:scale-[0.99] ${
                        active
                          ? pillRect
                            ? 'text-ink-primary font-semibold'
                            : 'bg-surface-card dark:bg-surface-elevated border border-border-default text-ink-primary font-semibold'
                          : 'text-ink-secondary hover:bg-black/[0.035] dark:hover:bg-white/[0.045] hover:text-ink-primary font-medium'
                      }`}
                    >
                      <span className="flex items-center gap-2.5 min-w-0">
                        <Icon
                          aria-hidden="true"
                          className={`h-4 w-4 shrink-0 transition-colors duration-150 ${
                            active
                              ? 'text-ink-success'
                              : 'text-ink-muted group-hover:text-ink-secondary'
                          }`}
                        />
                        <span className="truncate">{item.label}</span>
                      </span>
                      <span className="flex items-center gap-1.5 shrink-0">
                        {active && hasUnsavedChanges && (
                          <>
                            <span
                              aria-hidden="true"
                              title="有未保存的修改"
                              data-testid="sidebar-unsaved-dot"
                              className="h-2 w-2 rounded-full bg-indicator-warn ring-2 ring-indicator-warn/30"
                            />
                            <span className="sr-only">（有未保存的修改）</span>
                          </>
                        )}
                        {item.badge !== undefined && item.badge > 0 && (
                          <span
                            className={`rounded-md px-1.5 py-0.5 text-[11px] leading-none font-mono tabular-nums transition-colors duration-150 ${
                              active
                                ? 'bg-black/[0.06] dark:bg-white/[0.1] text-ink-primary font-medium'
                                : 'text-ink-muted group-hover:text-ink-secondary'
                            }`}
                          >
                            {item.badge}
                          </span>
                        )}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        );
      })}
      {pillRect && (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute top-0 left-0 rounded-lg bg-surface-card dark:bg-surface-elevated border border-border-default transition-[transform,width,height] duration-200 ease-[var(--ease-spring)]"
          style={{
            width: `${pillRect.width}px`,
            height: `${pillRect.height}px`,
            transform: `translate3d(${pillRect.left}px, ${pillRect.top}px, 0)`,
          }}
        />
      )}
    </nav>
  );
});
