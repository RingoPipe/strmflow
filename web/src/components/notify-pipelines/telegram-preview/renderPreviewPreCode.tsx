import type { ReactNode } from 'react';
import { normalizePreCodeLines } from './previewBlockHelpers';

export function renderPreCode(lang: string, text: string, key: string, isDark: boolean): ReactNode {
  const isDiff = lang.toLowerCase() === 'diff';
  const lines = normalizePreCodeLines(text);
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
