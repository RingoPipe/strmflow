import { type ReactNode, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';

// eslint-disable-next-line react-refresh/only-export-components
export function sanitizePreviewHref(raw: string): string {
  const trimmed = raw.trim();
  if (/^(?:https?:\/\/|tg:\/\/|mailto:)/i.test(trimmed)) {
    return trimmed;
  }
  return '#';
}

export function SpoilerSpan({ children, isDark }: { children: ReactNode; isDark: boolean }) {
  const [revealed, setRevealed] = useState(false);
  return (
    <span
      role="button"
      tabIndex={0}
      onClick={() => setRevealed((v) => !v)}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          setRevealed((v) => !v);
        }
      }}
      title={revealed ? '点击隐藏剧透' : '点击查看剧透'}
      className={
        revealed
          ? `cursor-pointer rounded px-1 py-0.5 transition-all ${
              isDark ? 'bg-white/10 text-slate-100' : 'bg-slate-200/80 text-slate-900'
            }`
          : `cursor-pointer select-none rounded px-1 py-0.5 text-transparent transition-all ${
              isDark
                ? 'bg-slate-500/75 hover:bg-slate-400/80'
                : 'bg-slate-400/75 hover:bg-slate-500/80'
            }`
      }
    >
      {children}
    </span>
  );
}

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
          onClick={() => setExpanded((v) => !v)}
          className={`mt-1 inline-flex items-center gap-0.5 text-[11px] font-medium hover:underline ${
            isDark ? 'text-[#5eead4]' : 'text-[#047857]'
          }`}
        >
          {expanded ? (
            <>
              <ChevronDown className="h-3 w-3" />
              收起引用
            </>
          ) : (
            <>
              <ChevronRight className="h-3 w-3" />
              展开全部
            </>
          )}
        </button>
      )}
    </div>
  );
}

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
        className={`flex w-full items-center gap-1.5 px-2.5 py-1.5 text-left text-[12px] font-medium transition-colors ${
          isDark
            ? 'text-slate-100 hover:bg-white/[0.03]'
            : 'text-slate-800 hover:bg-slate-900/[0.03]'
        }`}
      >
        {open ? (
          <ChevronDown className="h-3.5 w-3.5 shrink-0 opacity-70" />
        ) : (
          <ChevronRight className="h-3.5 w-3.5 shrink-0 opacity-70" />
        )}
        <span className="min-w-0 truncate">{summary}</span>
      </button>
      {open && (
        <div
          className={`border-t px-2.5 py-2 text-[12px] space-y-1.5 ${
            isDark ? 'border-white/[0.06] text-slate-300' : 'border-slate-900/[0.06] text-slate-600'
          }`}
        >
          {children}
        </div>
      )}
    </div>
  );
}

// eslint-disable-next-line react-refresh/only-export-components
export function renderPreCode(lang: string, text: string, key: string, isDark: boolean): ReactNode {
  const isDiff = lang.toLowerCase() === 'diff';
  const lines = text.replace(/^\n/, '').replace(/\n$/, '').split('\n');
  return (
    <div
      key={key}
      className={`overflow-x-auto rounded-lg border px-2.5 py-2 font-mono text-[11px] leading-[1.55] ${
        isDark
          ? 'border-white/[0.08] bg-[#131b24] text-slate-200'
          : 'border-slate-900/[0.08] bg-[#f4f7fb] text-slate-700'
      }`}
    >
      {lang && (
        <div
          className={`mb-1 text-[10px] font-semibold uppercase tracking-wider ${
            isDark ? 'text-[#7a90a8]' : 'text-slate-600'
          }`}
        >
          {lang}
        </div>
      )}
      <div className="space-y-0.5">
        {lines.map((line, idx) => {
          if (isDiff && line.startsWith('+')) {
            return (
              <div
                key={idx}
                className={`whitespace-pre ${isDark ? 'text-emerald-400' : 'text-emerald-700'}`}
              >
                {line}
              </div>
            );
          }
          if (isDiff && line.startsWith('-')) {
            return (
              <div
                key={idx}
                className={`whitespace-pre ${isDark ? 'text-rose-400' : 'text-rose-700'}`}
              >
                {line}
              </div>
            );
          }
          return (
            <div
              key={idx}
              className={`whitespace-pre ${isDark ? 'text-slate-300' : 'text-slate-600'}`}
            >
              {line || '\u00A0'}
            </div>
          );
        })}
      </div>
    </div>
  );
}
