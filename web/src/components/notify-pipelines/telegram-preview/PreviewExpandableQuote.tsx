import { type ReactNode, useState } from 'react';
import { DisclosureChevron } from '../../ui/CollapsiblePanel';

export function ExpandableQuote({
  children,
  expandable,
  isDark,
}: {
  children: ReactNode;
  expandable: boolean;
  isDark: boolean;
}) {
  const [expanded, setExpanded] = useState(!expandable);
  return (
    <div
      className={`relative rounded-lg border-l-[3px] px-2.5 py-1.5 text-[12px] leading-relaxed transition-colors ${
        isDark
          ? 'border-[#34d399] bg-[#34d399]/[0.10] text-[#dcebe4]'
          : 'border-[#059669] bg-[#059669]/[0.07] text-[#263830]'
      }`}
    >
      <span
        aria-hidden="true"
        className={`pointer-events-none absolute right-2 top-1 text-[13px] font-serif leading-none ${
          isDark ? 'text-[#34d399]/75' : 'text-[#059669]/65'
        }`}
      >
        ”
      </span>
      <div className={expandable && !expanded ? 'line-clamp-2 pr-4' : 'pr-4 space-y-1'}>
        {children}
      </div>
      {expandable && (
        <button
          type="button"
          aria-expanded={expanded}
          onClick={() => setExpanded((v) => !v)}
          className={`mt-1 inline-flex items-center gap-0.5 text-[11px] font-medium hover:underline ${
            isDark ? 'text-[#5eead4]' : 'text-[#047857]'
          }`}
        >
          <DisclosureChevron expanded={expanded} sizeCls="h-3 w-3" />
          <span>{expanded ? '收起引用' : '展开全部'}</span>
        </button>
      )}
    </div>
  );
}
