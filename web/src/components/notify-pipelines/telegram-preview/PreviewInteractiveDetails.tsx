import { type ReactNode, useId, useState } from 'react';
import { CollapsiblePanel, DisclosureChevron } from '../../ui/CollapsiblePanel';

export function InteractiveDetails({
  summary,
  children,
  defaultOpen,
  isDark,
}: {
  summary: ReactNode;
  children: ReactNode;
  defaultOpen: boolean;
  isDark: boolean;
}) {
  const [open, setOpen] = useState(defaultOpen);
  const contentId = useId();
  return (
    <div
      className={`rounded-lg border transition-colors ${
        isDark
          ? 'border-white/[0.08] bg-white/[0.03]'
          : 'border-slate-900/[0.08] bg-slate-900/[0.025]'
      }`}
    >
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        aria-controls={open ? contentId : undefined}
        className={`flex w-full items-center gap-1.5 px-2.5 py-1.5 text-left text-[12px] font-medium transition-colors ${
          isDark
            ? 'text-slate-100 hover:bg-white/[0.03]'
            : 'text-slate-800 hover:bg-slate-900/[0.03]'
        }`}
      >
        <DisclosureChevron expanded={open} sizeCls="h-3.5 w-3.5" className="opacity-70" />
        <span className="min-w-0 truncate">{summary}</span>
      </button>
      <CollapsiblePanel open={open} id={contentId}>
        <div
          className={`border-t px-2.5 py-2 text-[12px] space-y-1.5 ${
            isDark ? 'border-white/[0.06] text-slate-300' : 'border-slate-900/[0.06] text-slate-600'
          }`}
        >
          {children}
        </div>
      </CollapsiblePanel>
    </div>
  );
}
