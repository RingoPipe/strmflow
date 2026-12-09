import React, {
  createContext,
  forwardRef,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { createPortal } from 'react-dom';
import * as Dialog from '@radix-ui/react-dialog';
import {
  AlertTriangle,
  Check,
  Copy,
  Eye,
  EyeOff,
  HelpCircle,
  Play,
  Plus,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import type { PathRule, RegexMappingRule } from '../types';
import { api } from '../api';
import { getErrorMessage } from '../utils/error';

export const inputCls =
  'w-full h-9 max-lg:h-11 rounded-lg border border-slate-300/90 dark:border-zinc-700/90 hover:border-slate-400/90 dark:hover:border-zinc-600 bg-white dark:bg-zinc-900/95 px-3 text-[13.5px] leading-normal text-slate-900 dark:text-zinc-100 placeholder:text-ink-subtle shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus:border-blue-600 dark:focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20 focus:outline-none transition-all duration-150';

export const textareaCls =
  'w-full rounded-lg border border-slate-300/90 dark:border-zinc-700/90 hover:border-slate-400/90 dark:hover:border-zinc-600 bg-white dark:bg-zinc-900/95 p-3 text-[13.5px] leading-relaxed text-slate-900 dark:text-zinc-100 placeholder:text-ink-subtle shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus:border-blue-600 dark:focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20 focus:outline-none transition-all duration-150';

export const selectCls =
  'w-full h-9 max-lg:h-11 rounded-lg border border-slate-300/90 dark:border-zinc-700/90 hover:border-slate-400/90 dark:hover:border-zinc-600 bg-white dark:bg-zinc-900/95 px-3 text-[13.5px] leading-normal text-slate-900 dark:text-zinc-100 shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus:border-blue-600 dark:focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20 focus:outline-none transition-all duration-150';

export const selectInlineCls =
  'h-9 max-lg:h-11 rounded-lg border border-slate-300/90 dark:border-zinc-700/90 hover:border-slate-400/90 dark:hover:border-zinc-600 bg-white dark:bg-zinc-900/95 px-3 text-[13.5px] leading-normal text-slate-900 dark:text-zinc-100 shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus:border-blue-600 dark:focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20 focus:outline-none transition-all duration-150 shrink-0';

export const btnPrimaryCls =
  'inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg bg-blue-600 hover:bg-blue-700 active:scale-[0.98] disabled:opacity-50 disabled:cursor-not-allowed disabled:active:scale-100 px-3.5 text-[13px] leading-none font-medium text-white shadow-sm shadow-blue-600/15 hover:shadow focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 focus-visible:ring-offset-1 dark:focus-visible:ring-offset-zinc-900 transition-all duration-150 shrink-0';

export const btnSecondaryCls =
  'inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-slate-200/95 dark:border-zinc-700/90 bg-white dark:bg-zinc-900 hover:bg-slate-50 dark:hover:bg-zinc-800/90 hover:border-slate-300 dark:hover:border-zinc-600 active:scale-[0.98] disabled:opacity-50 disabled:cursor-not-allowed disabled:active:scale-100 px-3.5 text-[13px] leading-none font-medium text-slate-700 dark:text-zinc-200 shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 focus-visible:ring-offset-1 dark:focus-visible:ring-offset-zinc-900 transition-all duration-150 shrink-0';

// Crisp bordered mini-button for table row actions so actions never bleed into text
export const btnGhostCls =
  'inline-flex items-center justify-center gap-1 h-7 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-md border border-slate-200/90 dark:border-zinc-700/80 bg-slate-50/75 dark:bg-zinc-800/65 hover:bg-blue-50/90 hover:border-blue-200/90 hover:text-blue-600 dark:hover:bg-blue-950/50 dark:hover:border-blue-800/80 dark:hover:text-blue-400 active:scale-[0.97] disabled:opacity-40 disabled:active:scale-100 px-2.5 text-xs leading-none font-medium text-slate-700 dark:text-zinc-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-[color,background-color,border-color,transform] duration-150 shrink-0';

export const btnDangerCls =
  'inline-flex items-center justify-center gap-1 h-7 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-md border border-red-200/80 dark:border-red-900/60 bg-red-50/60 dark:bg-red-950/30 hover:bg-red-100/90 hover:border-red-300/80 dark:hover:bg-red-950/75 dark:hover:border-red-800/80 active:scale-[0.97] disabled:opacity-40 disabled:active:scale-100 px-2.5 text-xs leading-none font-medium text-red-600 dark:text-red-400 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-red-500/40 transition-[color,background-color,border-color,transform] duration-150 shrink-0';

export const tableThCls =
  'px-4 py-3 text-left text-[11.5px] font-semibold tracking-wide text-ink-muted bg-slate-50/85 dark:bg-zinc-900/95 border-b border-slate-200/80 dark:border-zinc-800 whitespace-nowrap';

export const tableTdCls =
  'px-4 py-3.5 text-[13.5px] leading-snug text-slate-800 dark:text-zinc-200 border-b border-slate-100/90 dark:border-zinc-800/60 align-middle tabular-nums';

export const stickyActionThCls =
  'px-4 py-3 text-right text-[11.5px] font-semibold tracking-wide text-ink-muted bg-slate-50 dark:bg-zinc-900 border-b border-slate-200/80 dark:border-zinc-800 whitespace-nowrap md:sticky md:right-0 md:z-10 md:shadow-[-8px_0_12px_-10px_rgba(15,23,42,0.12)] dark:md:shadow-[-8px_0_12px_-10px_rgba(0,0,0,0.45)]';

export const stickyActionTdCls =
  'px-4 py-3.5 text-right border-b border-slate-100/90 dark:border-zinc-800/60 align-middle whitespace-nowrap md:sticky md:right-0 bg-white dark:bg-[#121216] group-hover/row:bg-slate-50 dark:group-hover/row:bg-zinc-800 md:shadow-[-8px_0_12px_-10px_rgba(15,23,42,0.1)] dark:md:shadow-[-8px_0_12px_-10px_rgba(0,0,0,0.45)] transition-colors duration-150';

export function Toolbar({
  title,
  count,
  left,
  right,
}: {
  title?: string;
  count?: number;
  left?: React.ReactNode;
  right?: React.ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3">
      <div className="flex flex-wrap items-center gap-2.5">
        {(title !== undefined || count !== undefined) && (
          <div className="flex items-center gap-2 mr-1">
            {title && (
              <h2 className="text-base font-semibold tracking-tight text-slate-900 dark:text-zinc-100">
                {title}
              </h2>
            )}
            {count !== undefined && (
              <span className="inline-flex items-center rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-xs font-medium text-slate-600 dark:text-zinc-300 tabular-nums">
                {count} 条
              </span>
            )}
          </div>
        )}
        {left}
      </div>
      {right && <div className="flex flex-wrap items-center gap-2">{right}</div>}
    </div>
  );
}

export function Panel({
  title,
  headingLevel = 'h2',
  right,
  children,
  noPad = false,
  collapsed = false,
  className = '',
}: {
  title?: React.ReactNode;
  headingLevel?: 'h2' | 'h3' | 'h4';
  right?: React.ReactNode;
  children?: React.ReactNode;
  noPad?: boolean;
  collapsed?: boolean;
  className?: string;
}) {
  const headingId = useId();
  const HeadingTag = headingLevel;
  const containerClass = `w-full rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card transition-shadow duration-200 ${className}`;

  const content = (
    <>
      {(title || right) && (
        <div
          className={`flex flex-wrap items-center justify-between gap-2.5 px-5 py-3.5 ${
            collapsed ? '' : 'border-b border-slate-200/75 dark:border-zinc-800/85'
          }`}
        >
          {title && (
            <HeadingTag
              id={headingId}
              className="text-[13.5px] font-semibold leading-snug tracking-tight text-slate-800 dark:text-zinc-100"
            >
              {title}
            </HeadingTag>
          )}
          {right && <div className="flex flex-wrap items-center gap-2">{right}</div>}
        </div>
      )}
      {!collapsed && (
        <div
          className={
            noPad ? `overflow-hidden ${title || right ? 'rounded-b-xl' : 'rounded-xl'}` : 'p-5'
          }
        >
          {children}
        </div>
      )}
    </>
  );

  if (title) {
    return (
      <section aria-labelledby={headingId} className={containerClass}>
        {content}
      </section>
    );
  }

  return <div className={containerClass}>{content}</div>;
}

export interface UnderlineTabItem<T extends string> {
  key: T;
  label: string;
  count?: number | string;
  panelId?: string;
}

export function UnderlineTabs<T extends string>({
  tabs,
  active,
  onChange,
  right,
  ariaLabel,
  idPrefix,
}: {
  tabs: UnderlineTabItem<T>[];
  active: T;
  onChange: (k: T) => void;
  right?: React.ReactNode;
  ariaLabel?: string;
  idPrefix?: string;
}) {
  const autoPrefix = useId();
  const resolvedPrefix = idPrefix ?? autoPrefix;
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const activeIdx = tabs.findIndex((t) => t.key === active);
  const focusableIdx = activeIdx >= 0 ? activeIdx : 0;

  const handleKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>, idx: number) => {
    if (tabs.length === 0) return;
    let nextIdx: number | null = null;
    if (e.key === 'ArrowRight') {
      nextIdx = (idx + 1) % tabs.length;
    } else if (e.key === 'ArrowLeft') {
      nextIdx = (idx - 1 + tabs.length) % tabs.length;
    } else if (e.key === 'Home') {
      nextIdx = 0;
    } else if (e.key === 'End') {
      nextIdx = tabs.length - 1;
    }
    if (nextIdx === null) return;
    e.preventDefault();
    onChange(tabs[nextIdx].key);
    tabRefs.current[nextIdx]?.focus();
  };

  return (
    <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-200/85 dark:border-zinc-800/90">
      <div role="tablist" aria-label={ariaLabel} className="flex flex-wrap items-center gap-5">
        {tabs.map((t, idx) => {
          const isAct = active === t.key;
          const tabId = `${resolvedPrefix}-tab-${t.key}`;
          return (
            <button
              key={t.key}
              ref={(el) => {
                tabRefs.current[idx] = el;
              }}
              id={tabId}
              type="button"
              role="tab"
              aria-selected={isAct}
              aria-controls={isAct ? t.panelId : undefined}
              tabIndex={idx === focusableIdx ? 0 : -1}
              onClick={() => onChange(t.key)}
              onKeyDown={(e) => handleKeyDown(e, idx)}
              className={`relative min-h-[44px] lg:min-h-0 pb-2.5 pt-1 text-[13px] font-medium transition-colors duration-150 flex items-center gap-1.5 rounded-t focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 ${
                isAct
                  ? 'text-blue-600 dark:text-blue-400 font-semibold'
                  : 'text-ink-muted hover:text-ink-primary'
              }`}
            >
              <span>{t.label}</span>
              {t.count !== undefined && (
                <span
                  className={`rounded-full px-1.5 py-0.5 text-[11px] leading-none font-mono tabular-nums transition-colors duration-150 ${
                    isAct
                      ? 'bg-blue-50 text-blue-700 dark:bg-blue-950/70 dark:text-blue-300'
                      : 'bg-surface-badge text-ink-badge border border-border-badge/70'
                  }`}
                >
                  {t.count}
                </span>
              )}
              <span
                aria-hidden="true"
                className={`absolute bottom-0 left-0 right-0 h-0.5 rounded-full transition-all duration-200 ${
                  isAct
                    ? 'bg-blue-600 dark:bg-blue-400 opacity-100 scale-x-100'
                    : 'bg-transparent opacity-0 scale-x-75'
                }`}
              />
            </button>
          );
        })}
      </div>
      {right && <div className="pb-2 flex items-center gap-2">{right}</div>}
    </div>
  );
}

export function TabPanel({
  id,
  labelledBy,
  hidden = false,
  className = '',
  children,
}: {
  id: string;
  labelledBy?: string;
  hidden?: boolean;
  className?: string;
  children?: React.ReactNode;
}) {
  if (hidden) return null;
  return (
    <div id={id} role="tabpanel" aria-labelledby={labelledBy} tabIndex={0} className={className}>
      {children}
    </div>
  );
}

export function Tooltip({ text, label }: { text: string; label?: string }) {
  const tooltipId = useId();
  const [open, setOpen] = useState(false);
  const [coords, setCoords] = useState<{
    top: number;
    left: number;
    placement: 'right' | 'left';
  } | null>(null);
  const wrapperRef = useRef<HTMLSpanElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const tooltipRef = useRef<HTMLSpanElement | null>(null);
  const closeTimerRef = useRef<number | null>(null);
  const wasOpenAtPointerDownRef = useRef<boolean | null>(null);

  const clearCloseTimer = useCallback(() => {
    if (closeTimerRef.current !== null) {
      window.clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  }, []);

  const openTooltip = useCallback(() => {
    clearCloseTimer();
    setOpen(true);
  }, [clearCloseTimer]);

  const scheduleClose = useCallback(() => {
    clearCloseTimer();
    closeTimerRef.current = window.setTimeout(() => {
      closeTimerRef.current = null;
      setOpen(false);
    }, 120);
  }, [clearCloseTimer]);

  const updatePosition = useCallback(() => {
    const triggerEl = triggerRef.current;
    if (!triggerEl) return;
    const rect = triggerEl.getBoundingClientRect();
    const tooltipWidth = tooltipRef.current?.offsetWidth ?? 262;
    const tooltipHeight = tooltipRef.current?.offsetHeight ?? 48;
    const margin = 8;

    const fitsRight = rect.right + tooltipWidth + margin <= window.innerWidth;
    const placement: 'right' | 'left' = fitsRight ? 'right' : 'left';
    const rawLeft = placement === 'right' ? rect.right : rect.left - tooltipWidth;
    const left = Math.max(margin, Math.min(rawLeft, window.innerWidth - tooltipWidth - margin));

    const centerY = rect.top + rect.height / 2;
    const halfH = tooltipHeight / 2;
    const top = Math.max(margin + halfH, Math.min(centerY, window.innerHeight - margin - halfH));

    setCoords({ top, left, placement });
  }, []);

  useEffect(() => {
    return () => clearCloseTimer();
  }, [clearCloseTimer]);

  useLayoutEffect(() => {
    if (!open) {
      setCoords(null);
      return;
    }
    updatePosition();
  }, [open, text, updatePosition]);

  useEffect(() => {
    if (!open) return;
    const onScrollOrResize = () => updatePosition();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        clearCloseTimer();
        setOpen(false);
      }
    };
    window.addEventListener('scroll', onScrollOrResize, true);
    window.addEventListener('resize', onScrollOrResize);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('scroll', onScrollOrResize, true);
      window.removeEventListener('resize', onScrollOrResize);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [open, clearCloseTimer, updatePosition]);

  const ariaLabel = label ? `${label}说明` : '查看说明';

  return (
    <span
      ref={wrapperRef}
      className="relative inline-flex items-center align-middle ml-1"
      onMouseEnter={openTooltip}
      onMouseLeave={scheduleClose}
      onBlur={(e) => {
        const nextFocused = e.relatedTarget as Node | null;
        if (!e.currentTarget.contains(nextFocused) && !tooltipRef.current?.contains(nextFocused)) {
          wasOpenAtPointerDownRef.current = null;
          clearCloseTimer();
          setOpen(false);
        }
      }}
    >
      <button
        ref={triggerRef}
        type="button"
        aria-label={ariaLabel}
        aria-describedby={open ? tooltipId : undefined}
        onPointerDown={() => {
          wasOpenAtPointerDownRef.current = open;
        }}
        onFocus={openTooltip}
        onClick={(e) => {
          clearCloseTimer();
          const wasOpenBeforePointer = wasOpenAtPointerDownRef.current;
          wasOpenAtPointerDownRef.current = null;
          if (e.detail === 0) {
            setOpen((v) => !v);
            return;
          }
          if (wasOpenBeforePointer === false) {
            setOpen(true);
            return;
          }
          if (wasOpenBeforePointer === true) {
            setOpen(false);
            return;
          }
          setOpen((v) => !v);
        }}
        className="inline-flex items-center justify-center rounded-full text-ink-muted hover:text-ink-primary cursor-help focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 transition-colors duration-150"
      >
        <HelpCircle className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
      {open &&
        createPortal(
          <span
            ref={tooltipRef}
            id={tooltipId}
            role="tooltip"
            onMouseEnter={openTooltip}
            onMouseLeave={scheduleClose}
            style={
              coords
                ? {
                    top: coords.top,
                    left: coords.left,
                    transform: 'translateY(-50%)',
                  }
                : { top: -9999, left: -9999 }
            }
            className={`fixed z-[110] ${coords?.placement === 'left' ? 'pr-1.5' : 'pl-1.5'}`}
          >
            <span className="block w-64 max-w-[calc(100vw-2rem)] rounded-lg bg-slate-900/95 dark:bg-zinc-800/95 border border-slate-700/80 dark:border-zinc-700 px-2.5 py-1.5 text-[11px] font-normal text-slate-100 shadow-popover leading-relaxed">
              {text}
            </span>
          </span>,
          document.body
        )}
    </span>
  );
}

function getPopoverMenuItems(menuEl: HTMLElement | null): HTMLElement[] {
  if (!menuEl) return [];
  const roleItems = Array.from(
    menuEl.querySelectorAll<HTMLElement>(
      '[role="menuitem"]:not(:disabled):not([aria-disabled="true"])'
    )
  );
  if (roleItems.length > 0) return roleItems;
  return Array.from(
    menuEl.querySelectorAll<HTMLElement>(
      'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])'
    )
  );
}

export function PopoverMenu({
  open,
  onClose,
  top,
  left,
  triggerRef,
  triggerEl,
  ariaLabel,
  className = '',
  children,
}: {
  open: boolean;
  onClose: () => void;
  top: number;
  left: number;
  triggerRef?: React.RefObject<HTMLElement | null>;
  triggerEl?: HTMLElement | null;
  ariaLabel?: string;
  className?: string;
  children: React.ReactNode;
}) {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const triggerRefLatest = useRef(triggerRef);
  triggerRefLatest.current = triggerRef;
  const triggerElLatest = useRef(triggerEl);
  triggerElLatest.current = triggerEl;

  const closeAndRestoreFocus = useCallback(() => {
    const target = triggerRefLatest.current?.current ?? triggerElLatest.current ?? null;
    onCloseRef.current();
    if (target && target.isConnected) {
      target.focus();
    }
  }, []);

  // Move focus into the menu only when transitioning to open so parent re-renders
  // (e.g. polling with fresh inline onClose callbacks) never yank focus back to item 1.
  useEffect(() => {
    if (!open) return;
    const menuEl = menuRef.current;
    if (!menuEl) return;
    const items = getPopoverMenuItems(menuEl);
    (items[0] ?? menuEl).focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const menuEl = menuRef.current;
      if (e.key === 'Escape' || e.key === 'Tab') {
        e.preventDefault();
        e.stopPropagation();
        closeAndRestoreFocus();
        return;
      }

      if (!menuEl) return;
      const items = getPopoverMenuItems(menuEl);
      if (items.length === 0) return;

      const activeIdx = items.indexOf(document.activeElement as HTMLElement);
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        e.stopPropagation();
        const nextIdx = activeIdx < 0 ? 0 : (activeIdx + 1) % items.length;
        items[nextIdx].focus();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        e.stopPropagation();
        const prevIdx =
          activeIdx < 0 ? items.length - 1 : (activeIdx - 1 + items.length) % items.length;
        items[prevIdx].focus();
      } else if (e.key === 'Home') {
        e.preventDefault();
        e.stopPropagation();
        items[0].focus();
      } else if (e.key === 'End') {
        e.preventDefault();
        e.stopPropagation();
        items[items.length - 1].focus();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [open, closeAndRestoreFocus]);

  if (!open) return null;

  return createPortal(
    <>
      <div
        aria-hidden="true"
        className="fixed inset-0 z-[75]"
        onClick={closeAndRestoreFocus}
        onContextMenu={(e) => {
          e.preventDefault();
          closeAndRestoreFocus();
        }}
      />
      <div
        ref={menuRef}
        role="menu"
        aria-label={ariaLabel}
        tabIndex={-1}
        style={{ top, left }}
        className={`fixed z-[80] focus:outline-none ${className}`}
      >
        {children}
      </div>
    </>,
    document.body
  );
}

export interface FormFieldContextValue {
  controlId: string;
  labelId: string;
  hintId?: string;
  required?: boolean;
  group?: boolean;
}

export const FormFieldContext = createContext<FormFieldContextValue | null>(null);

export function useFormField(): FormFieldContextValue | null {
  return useContext(FormFieldContext);
}

export const FieldInput = forwardRef<HTMLInputElement, React.InputHTMLAttributes<HTMLInputElement>>(
  function FieldInput(
    { id, className, 'aria-describedby': ariaDescribedBy, 'aria-required': ariaRequired, ...rest },
    ref
  ) {
    const field = useFormField();
    const resolvedId = id ?? (field && !field.group ? field.controlId : undefined);
    const resolvedDescribedBy = ariaDescribedBy ?? field?.hintId;
    const resolvedRequired =
      ariaRequired ?? (field && !field.group && field.required ? true : undefined);
    return (
      <input
        ref={ref}
        id={resolvedId}
        aria-describedby={resolvedDescribedBy}
        aria-required={resolvedRequired}
        className={className ?? inputCls}
        {...rest}
      />
    );
  }
);

export const FieldSelect = forwardRef<
  HTMLSelectElement,
  React.SelectHTMLAttributes<HTMLSelectElement>
>(function FieldSelect(
  { id, className, 'aria-describedby': ariaDescribedBy, 'aria-required': ariaRequired, ...rest },
  ref
) {
  const field = useFormField();
  const resolvedId = id ?? (field && !field.group ? field.controlId : undefined);
  const resolvedDescribedBy = ariaDescribedBy ?? field?.hintId;
  const resolvedRequired =
    ariaRequired ?? (field && !field.group && field.required ? true : undefined);
  return (
    <select
      ref={ref}
      id={resolvedId}
      aria-describedby={resolvedDescribedBy}
      aria-required={resolvedRequired}
      className={className ?? selectCls}
      {...rest}
    />
  );
});

export const FieldTextarea = forwardRef<
  HTMLTextAreaElement,
  React.TextareaHTMLAttributes<HTMLTextAreaElement>
>(function FieldTextarea(
  { id, className, 'aria-describedby': ariaDescribedBy, 'aria-required': ariaRequired, ...rest },
  ref
) {
  const field = useFormField();
  const resolvedId = id ?? (field && !field.group ? field.controlId : undefined);
  const resolvedDescribedBy = ariaDescribedBy ?? field?.hintId;
  const resolvedRequired =
    ariaRequired ?? (field && !field.group && field.required ? true : undefined);
  return (
    <textarea
      ref={ref}
      id={resolvedId}
      aria-describedby={resolvedDescribedBy}
      aria-required={resolvedRequired}
      className={className ?? textareaCls}
      {...rest}
    />
  );
});

export interface FilterSelectProps extends Omit<
  React.SelectHTMLAttributes<HTMLSelectElement>,
  'aria-label'
> {
  label: string;
}

export function FilterSelect({
  label,
  className = selectInlineCls,
  children,
  ...rest
}: FilterSelectProps) {
  return (
    <select aria-label={label} className={className} {...rest}>
      {children}
    </select>
  );
}

export interface SearchFieldProps {
  value: string;
  onChange: (value: string) => void;
  label: string;
  placeholder?: string;
  className?: string;
  inputClassName?: string;
  clearLabel?: string;
  onClear?: () => void;
}

export function SearchField({
  value,
  onChange,
  label,
  placeholder,
  className = 'w-56',
  inputClassName,
  clearLabel = '清空搜索',
  onClear,
}: SearchFieldProps) {
  return (
    <div className={`relative ${className}`}>
      <Search
        aria-hidden="true"
        className="h-3.5 w-3.5 text-ink-muted absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none"
      />
      <input
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label={label}
        className={inputClassName ?? `${inputCls} pl-8 ${value ? 'pr-11 lg:pr-8' : ''}`}
      />
      {value && (
        <button
          type="button"
          aria-label={clearLabel}
          title={clearLabel}
          onClick={() => {
            if (onClear) {
              onClear();
            } else {
              onChange('');
            }
          }}
          className="absolute right-0 lg:right-1.5 top-1/2 -translate-y-1/2 inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-0.5 text-ink-muted hover:text-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
        >
          <X className="h-3.5 w-3.5 lg:h-3 lg:w-3" />
        </button>
      )}
    </div>
  );
}

export function FormRow({
  label,
  required,
  tip,
  extra,
  fullWidth = false,
  group = false,
  children,
}: {
  label: string;
  required?: boolean;
  tip?: string;
  extra?: React.ReactNode;
  fullWidth?: boolean;
  group?: boolean;
  children: React.ReactNode;
}) {
  const baseId = useId();
  const controlId = `${baseId}-control`;
  const labelId = `${baseId}-label`;
  const hintId = extra ? `${baseId}-hint` : undefined;
  const ctxValue: FormFieldContextValue = {
    controlId,
    labelId,
    hintId,
    required,
    group,
  };

  if (group) {
    return (
      <FormFieldContext.Provider value={ctxValue}>
        <fieldset aria-describedby={hintId} className="min-w-0 border-0 p-0 m-0">
          <legend id={labelId} className="sr-only">
            {label}
          </legend>
          <div className="grid grid-cols-1 sm:grid-cols-[160px_1fr] gap-1.5 sm:gap-4 items-start py-2">
            <div className="sm:pt-1.5 text-[13px] font-medium text-slate-700 dark:text-zinc-300 flex items-center">
              <span aria-hidden="true">{label}</span>
              {required && (
                <span className="text-red-600 dark:text-red-400 ml-0.5" aria-hidden="true">
                  *
                </span>
              )}
              {tip && <Tooltip text={tip} label={label} />}
            </div>
            <div className={fullWidth ? 'min-w-0 w-full' : 'min-w-0 max-w-xl w-full'}>
              {children}
              {extra && (
                <div id={hintId} className="mt-1 text-xs text-ink-muted">
                  {extra}
                </div>
              )}
            </div>
          </div>
        </fieldset>
      </FormFieldContext.Provider>
    );
  }

  return (
    <FormFieldContext.Provider value={ctxValue}>
      <div className="grid grid-cols-1 sm:grid-cols-[160px_1fr] gap-1.5 sm:gap-4 items-start py-2">
        <div className="sm:pt-1.5 text-[13px] font-medium text-slate-700 dark:text-zinc-300 flex items-center">
          <label id={labelId} htmlFor={controlId} className="inline-flex items-center">
            <span>{label}</span>
            {required && (
              <span className="text-red-600 dark:text-red-400 ml-0.5" aria-hidden="true">
                *
              </span>
            )}
          </label>
          {tip && <Tooltip text={tip} label={label} />}
        </div>
        <div className={fullWidth ? 'min-w-0 w-full' : 'min-w-0 max-w-xl w-full'}>
          {children}
          {extra && (
            <div id={hintId} className="mt-1 text-xs text-ink-muted">
              {extra}
            </div>
          )}
        </div>
      </div>
    </FormFieldContext.Provider>
  );
}

export function StatusDot({
  on,
  label,
  pulse = false,
}: {
  on: boolean;
  label?: string;
  pulse?: boolean;
}) {
  return (
    <span className="inline-flex items-center gap-1.5 text-xs leading-none">
      <span className="relative inline-flex h-2 w-2 shrink-0 items-center justify-center">
        {on && pulse && (
          <span
            aria-hidden="true"
            className="status-pulse-ring absolute inset-0 rounded-full bg-emerald-500/60"
          />
        )}
        <span
          className={`relative h-2 w-2 rounded-full transition-colors duration-200 ${
            on ? 'bg-emerald-500' : 'bg-slate-500 dark:bg-zinc-500'
          }`}
        />
      </span>
      {label && <span className={on ? 'text-ink-secondary' : 'text-ink-muted'}>{label}</span>}
    </span>
  );
}

export function Skeleton({ className = '' }: { className?: string }) {
  return <div aria-hidden="true" className={`skeleton-shimmer rounded-md ${className}`} />;
}

export function CopyButton({ text, label = '复制' }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      onClick={() => {
        navigator.clipboard.writeText(text || '');
        setCopied(true);
        setTimeout(() => setCopied(false), 1200);
      }}
      className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-md border border-slate-300 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 hover:bg-slate-100 dark:hover:bg-zinc-700 px-2.5 text-xs text-slate-600 dark:text-zinc-300 shrink-0"
    >
      {copied ? (
        <Check className="h-3.5 w-3.5 text-emerald-500" />
      ) : (
        <Copy className="h-3.5 w-3.5" />
      )}
      <span>{copied ? '已复制' : label}</span>
    </button>
  );
}

export function SecretInput({
  value,
  onChange,
  placeholder,
  id,
  ariaLabel,
}: {
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
  id?: string;
  ariaLabel?: string;
}) {
  const [visible, setVisible] = useState(false);
  const [copied, setCopied] = useState(false);
  const field = useFormField();
  const resolvedId = id ?? (field && !field.group ? field.controlId : undefined);
  return (
    <div className="relative flex items-center">
      <input
        id={resolvedId}
        type={visible ? 'text' : 'password'}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label={ariaLabel}
        aria-describedby={field?.hintId}
        aria-required={field && !field.group && field.required ? true : undefined}
        className={`${inputCls} ${value ? 'pr-36 lg:pr-24' : 'pr-12 lg:pr-10'} font-mono text-xs`}
      />
      <div className="absolute right-0 lg:right-1 flex items-center gap-0.5">
        <button
          type="button"
          title={visible ? '隐藏' : '显示'}
          aria-label={visible ? '隐藏' : '显示'}
          aria-pressed={visible}
          onClick={() => setVisible((v) => !v)}
          className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-1 text-ink-muted hover:text-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
        >
          {visible ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
        </button>
        {value && (
          <button
            type="button"
            title="复制"
            aria-label="复制"
            onClick={() => {
              navigator.clipboard.writeText(value);
              setCopied(true);
              setTimeout(() => setCopied(false), 1200);
            }}
            className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-1 text-ink-muted hover:text-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
          >
            {copied ? (
              <Check className="h-3.5 w-3.5 text-emerald-500" />
            ) : (
              <Copy className="h-3.5 w-3.5" />
            )}
          </button>
        )}
        {value && (
          <button
            type="button"
            title="清空"
            aria-label="清空"
            onClick={() => onChange('')}
            className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-1 text-ink-muted hover:text-red-600 dark:hover:text-red-400 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        )}
      </div>
    </div>
  );
}

export function Switch({
  checked,
  onChange,
  label,
  ariaLabel,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label?: string;
  ariaLabel?: string;
}) {
  const field = useFormField();
  const localLabelId = useId();
  const bindRowControl = Boolean(field && !field.group && !ariaLabel);
  const labelledBy = ariaLabel
    ? undefined
    : bindRowControl && label
      ? `${field!.labelId} ${localLabelId}`
      : label
        ? localLabelId
        : bindRowControl
          ? field!.labelId
          : undefined;
  return (
    <label className="inline-flex items-center gap-2 cursor-pointer select-none">
      <button
        type="button"
        role="switch"
        id={bindRowControl ? field!.controlId : undefined}
        aria-checked={checked}
        aria-label={ariaLabel}
        aria-labelledby={labelledBy}
        aria-describedby={bindRowControl ? field!.hintId : undefined}
        onClick={() => onChange(!checked)}
        className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-9 shrink-0 rounded-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 focus-visible:ring-offset-1 dark:focus-visible:ring-offset-zinc-900"
      >
        <span
          className={`relative inline-flex h-5 w-9 shrink-0 rounded-full border-2 border-transparent transition-colors duration-200 ${
            checked ? 'bg-blue-600' : 'bg-slate-300 dark:bg-zinc-700'
          }`}
        >
          <span
            className={`pointer-events-none inline-block h-4 w-4 transform rounded-full bg-white shadow-sm transition-transform duration-200 ${
              checked ? 'translate-x-4' : 'translate-x-0'
            }`}
          />
        </span>
      </button>
      {label && (
        <span id={localLabelId} className="text-[13px] text-slate-700 dark:text-zinc-300">
          {label}
        </span>
      )}
    </label>
  );
}

export function Modal({
  open = true,
  title,
  widthCls = 'max-w-3xl',
  onClose,
  closeLabel = '关闭弹窗',
  footer,
  children,
}: {
  open?: boolean;
  title: string;
  widthCls?: string;
  onClose: () => void;
  closeLabel?: string;
  footer?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/45 dark:bg-black/65 backdrop-blur-[2px] p-4 data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out">
          <Dialog.Content
            aria-modal="true"
            aria-describedby={undefined}
            onEscapeKeyDown={(event) => {
              event.preventDefault();
              onClose();
            }}
            onPointerDownOutside={(event) => {
              const target = event.target as HTMLElement | null;
              if (target?.closest('[role="tooltip"]')) {
                event.preventDefault();
                return;
              }
              event.preventDefault();
              onClose();
            }}
            className={`w-full ${widthCls} max-h-[90vh] flex flex-col rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-elevated text-slate-900 dark:text-zinc-100 shadow-modal overflow-hidden focus:outline-none data-[state=open]:animate-modal-content-in data-[state=closed]:animate-modal-content-out`}
          >
            <div className="flex items-center justify-between px-5 py-3.5 border-b border-slate-200/80 dark:border-zinc-800/90">
              <Dialog.Title asChild>
                <h3 className="text-sm font-semibold tracking-tight text-slate-900 dark:text-zinc-100">
                  {title}
                </h3>
              </Dialog.Title>
              <Dialog.Close asChild>
                <button
                  type="button"
                  aria-label={closeLabel}
                  className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:p-1.5 rounded-lg text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800 hover:text-ink-primary active:scale-95 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 focus-visible:ring-offset-1 dark:focus-visible:ring-offset-zinc-900 transition-all duration-150"
                >
                  <X className="h-4 w-4" aria-hidden="true" />
                </button>
              </Dialog.Close>
            </div>
            <div className="flex-1 overflow-y-auto p-5">{children}</div>
            {footer && (
              <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-slate-200/80 dark:border-zinc-800/90 bg-slate-50/75 dark:bg-zinc-900/85">
                {footer}
              </div>
            )}
          </Dialog.Content>
        </Dialog.Overlay>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export interface ConfirmOptions {
  title?: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

export function ConfirmDialog({
  open,
  title = '确认操作',
  message,
  confirmLabel = '确认',
  cancelLabel = '取消',
  danger = true,
  onConfirm,
  onCancel,
  onCloseAutoFocus,
}: {
  open: boolean;
  title?: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  onCloseAutoFocus?: (event: Event) => void;
}) {
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) onCancel();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[60] flex items-center justify-center bg-slate-950/50 dark:bg-black/70 backdrop-blur-[2px] p-4 data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out">
          <Dialog.Content
            aria-modal="true"
            onCloseAutoFocus={onCloseAutoFocus}
            onEscapeKeyDown={(event) => {
              event.preventDefault();
              onCancel();
            }}
            onPointerDownOutside={(event) => {
              event.preventDefault();
              onCancel();
            }}
            className="w-full max-w-md flex flex-col rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-elevated text-slate-900 dark:text-zinc-100 shadow-modal overflow-hidden focus:outline-none data-[state=open]:animate-modal-content-in data-[state=closed]:animate-modal-content-out"
          >
            <div className="flex items-center justify-between px-5 py-3.5 border-b border-slate-200/80 dark:border-zinc-800/90">
              <div className="flex items-center gap-2.5 min-w-0">
                <span
                  aria-hidden="true"
                  className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-lg ${
                    danger
                      ? 'bg-red-50 dark:bg-red-950/60 text-red-600 dark:text-red-400'
                      : 'bg-blue-50 dark:bg-blue-950/60 text-blue-600 dark:text-blue-400'
                  }`}
                >
                  <AlertTriangle className="h-4 w-4" />
                </span>
                <Dialog.Title asChild>
                  <h3 className="text-sm font-semibold tracking-tight text-slate-900 dark:text-zinc-100 truncate">
                    {title}
                  </h3>
                </Dialog.Title>
              </div>
              <Dialog.Close asChild>
                <button
                  type="button"
                  aria-label="关闭确认弹窗"
                  className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:p-1.5 rounded-lg text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800 hover:text-ink-primary active:scale-95 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 focus-visible:ring-offset-1 dark:focus-visible:ring-offset-zinc-900 transition-all duration-150"
                >
                  <X className="h-4 w-4" aria-hidden="true" />
                </button>
              </Dialog.Close>
            </div>
            <div className="p-5">
              <Dialog.Description className="text-[13.5px] leading-relaxed text-slate-600 dark:text-zinc-300 whitespace-pre-line break-words">
                {message}
              </Dialog.Description>
            </div>
            <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-slate-200/80 dark:border-zinc-800/90 bg-slate-50/75 dark:bg-zinc-900/85">
              <button type="button" onClick={onCancel} className={btnSecondaryCls}>
                {cancelLabel}
              </button>
              <button
                type="button"
                onClick={onConfirm}
                className={
                  danger
                    ? 'inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-9 rounded-lg bg-red-600 hover:bg-red-700 active:scale-[0.98] px-3.5 text-[13px] leading-none font-medium text-white shadow-sm shadow-red-600/15 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-red-500/50 focus-visible:ring-offset-1 dark:focus-visible:ring-offset-zinc-900 transition-all duration-150 shrink-0'
                    : btnPrimaryCls
                }
              >
                {confirmLabel}
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Overlay>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

type ConfirmFn = (options: ConfirmOptions | string) => Promise<boolean>;

const ConfirmContext = createContext<ConfirmFn | null>(null);

export function ConfirmProvider({ children }: { children: React.ReactNode }) {
  const [state, setState] = useState<(ConfirmOptions & { open: boolean }) | null>(null);
  const resolverRef = useRef<((value: boolean) => void) | null>(null);
  const triggerRef = useRef<HTMLElement | null>(null);

  const restoreFocus = useCallback(() => {
    const el = triggerRef.current;
    triggerRef.current = null;
    if (el && el.isConnected && typeof el.focus === 'function') {
      el.focus();
    }
  }, []);

  const settle = useCallback((result: boolean) => {
    const resolve = resolverRef.current;
    resolverRef.current = null;
    setState((prev) => (prev ? { ...prev, open: false } : null));
    if (resolve) resolve(result);
  }, []);

  useEffect(() => {
    return () => {
      if (resolverRef.current) {
        resolverRef.current(false);
        resolverRef.current = null;
      }
    };
  }, []);

  const confirmFn = useCallback<ConfirmFn>((options) => {
    if (resolverRef.current) {
      resolverRef.current(false);
      resolverRef.current = null;
    }
    triggerRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const normalized: ConfirmOptions = typeof options === 'string' ? { message: options } : options;
    setState({ ...normalized, open: true });
    return new Promise<boolean>((resolve) => {
      resolverRef.current = resolve;
    });
  }, []);

  return (
    <ConfirmContext.Provider value={confirmFn}>
      {children}
      <ConfirmDialog
        open={Boolean(state?.open)}
        title={state?.title}
        message={state?.message ?? ''}
        confirmLabel={state?.confirmLabel}
        cancelLabel={state?.cancelLabel}
        danger={state?.danger}
        onConfirm={() => settle(true)}
        onCancel={() => settle(false)}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          restoreFocus();
        }}
      />
    </ConfirmContext.Provider>
  );
}

export function useConfirm(): ConfirmFn {
  const ctx = useContext(ConfirmContext);
  if (!ctx) {
    throw new Error('useConfirm must be used within a ConfirmProvider');
  }
  return ctx;
}

export function PathRulesEditor({
  rules,
  onChange,
  fromPlaceholder = '源路径前缀',
  toPlaceholder = '目标路径前缀',
}: {
  rules: PathRule[];
  onChange: (next: PathRule[]) => void;
  fromPlaceholder?: string;
  toPlaceholder?: string;
}) {
  return (
    <div className="space-y-1.5">
      {rules.map((r, idx) => (
        <div key={idx} className="grid grid-cols-[1fr_auto_1fr_auto] gap-1.5 items-center">
          <input
            value={r.from_prefix}
            onChange={(e) => {
              const next = [...rules];
              next[idx] = { ...next[idx], from_prefix: e.target.value };
              onChange(next);
            }}
            placeholder={fromPlaceholder}
            aria-label={`${fromPlaceholder} ${idx + 1}`}
            className={`${inputCls} font-mono text-xs`}
          />
          <span className="text-xs text-ink-muted font-mono" aria-hidden="true">
            →
          </span>
          <input
            value={r.to_prefix}
            onChange={(e) => {
              const next = [...rules];
              next[idx] = { ...next[idx], to_prefix: e.target.value };
              onChange(next);
            }}
            placeholder={toPlaceholder}
            aria-label={`${toPlaceholder} ${idx + 1}`}
            className={`${inputCls} font-mono text-xs`}
          />
          <button
            type="button"
            aria-label={`删除第 ${idx + 1} 条前缀映射`}
            title="删除前缀映射"
            onClick={() => onChange(rules.filter((_, i) => i !== idx))}
            className={btnDangerCls}
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      ))}
      <button
        type="button"
        onClick={() => onChange([...rules, { from_prefix: '', to_prefix: '' }])}
        className={btnSecondaryCls}
      >
        <Plus className="h-3.5 w-3.5" /> 添加前缀映射
      </button>
    </div>
  );
}

export function RegexRulesEditor({
  rules,
  onChange,
  sharedRules = [],
  showTester = true,
}: {
  rules: RegexMappingRule[];
  onChange: (next: RegexMappingRule[]) => void;
  sharedRules?: RegexMappingRule[];
  showTester?: boolean;
}) {
  const [samplePath, setSamplePath] = useState('/my-drive/动漫/S01E01.mkv');
  const [previewOut, setPreviewOut] = useState<{ output_path: string; matched: boolean } | null>(
    null
  );
  const [previewErr, setPreviewErr] = useState('');

  const runPreview = async () => {
    setPreviewErr('');
    try {
      const res = await api.previewRegexRules({
        sample_path: samplePath,
        shared_rules: sharedRules,
        rules,
      });
      setPreviewOut(res);
    } catch (e: unknown) {
      setPreviewErr(getErrorMessage(e));
    }
  };

  return (
    <div className="space-y-2">
      {rules.map((r, idx) => (
        <div key={idx} className="grid grid-cols-[1fr_auto_1fr_auto] gap-1.5 items-center">
          <input
            value={r.regex}
            onChange={(e) => {
              const next = [...rules];
              next[idx] = { ...next[idx], regex: e.target.value };
              onChange(next);
            }}
            placeholder="正则表达式 (如 ^/my-drive/(.*)$)"
            aria-label={`正则表达式 ${idx + 1}`}
            className={`${inputCls} font-mono text-xs`}
          />
          <span className="text-xs text-ink-muted font-mono" aria-hidden="true">
            ⇒
          </span>
          <input
            value={r.replacement}
            onChange={(e) => {
              const next = [...rules];
              next[idx] = { ...next[idx], replacement: e.target.value };
              onChange(next);
            }}
            placeholder="替换值 (如 /gd2/$1)"
            aria-label={`替换值 ${idx + 1}`}
            className={`${inputCls} font-mono text-xs`}
          />
          <button
            type="button"
            aria-label={`删除第 ${idx + 1} 条正则规则`}
            title="删除正则规则"
            onClick={() => onChange(rules.filter((_, i) => i !== idx))}
            className={btnDangerCls}
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      ))}

      <button
        type="button"
        onClick={() => onChange([...rules, { regex: '', replacement: '' }])}
        className={btnSecondaryCls}
      >
        <Plus className="h-3.5 w-3.5" /> 添加正则规则
      </button>

      {showTester && (
        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-950/60 p-2.5 space-y-1.5 max-w-2xl">
          <div className="flex gap-1.5">
            <input
              value={samplePath}
              onChange={(e) => setSamplePath(e.target.value)}
              placeholder="输入测试路径..."
              aria-label="测试路径"
              className={`${inputCls} font-mono text-xs flex-1`}
            />
            <button type="button" onClick={runPreview} className={btnSecondaryCls}>
              <Play className="h-3.5 w-3.5" /> 测试匹配
            </button>
          </div>
          {previewErr && <div className="text-xs text-red-600 dark:text-red-400">{previewErr}</div>}
          {previewOut && (
            <div className="text-xs font-mono flex items-center gap-2">
              <span
                className={
                  previewOut.matched
                    ? 'text-emerald-700 dark:text-emerald-400'
                    : 'text-amber-700 dark:text-amber-400'
                }
              >
                [{previewOut.matched ? '命中' : '未命中'}]
              </span>
              <span className="truncate">{previewOut.output_path}</span>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export function HeadersEditor({
  headers,
  onChange,
}: {
  headers: Record<string, string>;
  onChange: (next: Record<string, string>) => void;
}) {
  const entries = Object.entries(headers || {});

  const updateKey = (oldKey: string, newKey: string, val: string) => {
    const next: Record<string, string> = {};
    for (const [k, v] of entries) {
      next[k === oldKey ? newKey : k] = k === oldKey ? val : v;
    }
    onChange(next);
  };

  const addHeader = () => {
    let idx = entries.length + 1;
    let key = `X-Header-${idx}`;
    while (key in (headers || {})) {
      idx++;
      key = `X-Header-${idx}`;
    }
    onChange({ ...(headers || {}), [key]: '' });
  };

  return (
    <div className="space-y-1.5">
      {entries.map(([k, v], i) => (
        <div key={i} className="grid grid-cols-[1fr_1.5fr_auto] gap-1.5 items-center">
          <input
            value={k}
            onChange={(e) => updateKey(k, e.target.value, v)}
            placeholder="Header 名称"
            aria-label={`Header 名称 ${i + 1}`}
            className={`${inputCls} font-mono text-xs`}
          />
          <input
            value={v}
            onChange={(e) => onChange({ ...headers, [k]: e.target.value })}
            placeholder="Header 值"
            aria-label={`Header 值 ${i + 1}`}
            className={`${inputCls} font-mono text-xs`}
          />
          <button
            type="button"
            aria-label={`删除第 ${i + 1} 条请求头`}
            title="删除请求头"
            onClick={() => {
              const next = { ...headers };
              delete next[k];
              onChange(next);
            }}
            className={btnDangerCls}
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      ))}
      <button type="button" onClick={addHeader} className={btnSecondaryCls}>
        <Plus className="h-3.5 w-3.5" /> 添加请求头
      </button>
    </div>
  );
}
