import { type ReactNode, useState } from 'react';

export function SpoilerSpan({ children, isDark }: { children: ReactNode; isDark: boolean }) {
  const [revealed, setRevealed] = useState(false);
  return (
    <span
      role="button"
      tabIndex={0}
      aria-pressed={revealed}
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
