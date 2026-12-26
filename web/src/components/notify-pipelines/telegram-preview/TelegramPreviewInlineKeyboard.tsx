import { ArrowUpRight } from 'lucide-react';
import type { PreviewInlineButton } from '../telegram-templates/templateEngine';
import { getKeyboardButtonClass } from './telegramPreviewHelpers';

interface TelegramPreviewInlineKeyboardProps {
  rows: PreviewInlineButton[][];
  isDark: boolean;
}

export function TelegramPreviewInlineKeyboard({
  rows,
  isDark,
}: TelegramPreviewInlineKeyboardProps) {
  if (rows.length === 0) return null;

  return (
    <div className="space-y-1.5">
      {rows.map((row, rowIdx) => (
        <div
          key={`kb-row-${rowIdx}`}
          className="grid gap-1.5"
          style={{ gridTemplateColumns: `repeat(${row.length}, minmax(0, 1fr))` }}
        >
          {row.map((btn, btnIdx) => {
            const colorCls = getKeyboardButtonClass(btn.style, isDark);
            return (
              <div
                key={`kb-btn-${rowIdx}-${btnIdx}`}
                title={btn.url}
                className={`relative truncate rounded-[11px] px-3 py-1.5 pr-6 text-center text-[11.5px] font-medium backdrop-blur-xs transition-colors ${colorCls}`}
              >
                <span className="truncate">{btn.text}</span>
                <ArrowUpRight
                  className="absolute right-2 top-2 h-3 w-3 opacity-65"
                  aria-hidden="true"
                />
              </div>
            );
          })}
        </div>
      ))}
    </div>
  );
}
