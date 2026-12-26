import { type ReactNode, memo, useEffect, useMemo, useRef, useState } from 'react';
import type { PreviewInlineButton, TelegramRenderMode } from './telegram-templates/templateEngine';
import { TelegramPreviewInlineKeyboard } from './telegram-preview/TelegramPreviewInlineKeyboard';
import { TelegramPreviewToolbar } from './telegram-preview/TelegramPreviewToolbar';
import {
  parseTelegramPreviewNodes,
  resolveEffectiveButtonRows,
  resolvePreviewPosterUrl,
  type TelegramPosterStyle,
  type TelegramPreviewDevice,
  type TelegramPreviewTheme,
} from './telegram-preview/telegramPreviewHelpers';

export type { TelegramPosterStyle, TelegramPreviewDevice, TelegramPreviewTheme };

export interface TelegramRichPreviewProps {
  htmlText: string;
  parseMode: TelegramRenderMode;
  isEmbyEvent: boolean;
  showEmbyButtons: boolean;
  inlineButtons?: PreviewInlineButton[][];
  posterStyle?: TelegramPosterStyle;
  onPosterStyleChange?: (next: TelegramPosterStyle) => void;
  scenarioKey?: string;
  posterTitle?: string;
  compact?: boolean;
  showToolbar?: boolean;
  className?: string;
}

export const TelegramRichPreview = memo(function TelegramRichPreview({
  htmlText,
  parseMode,
  isEmbyEvent,
  showEmbyButtons,
  inlineButtons,
  posterStyle = 'backdrop',
  onPosterStyleChange,
  scenarioKey,
  compact = false,
  showToolbar = true,
  className = '',
}: TelegramRichPreviewProps) {
  const [device, setDevice] = useState<TelegramPreviewDevice>('desktop');
  const [previewTheme, setPreviewTheme] = useState<TelegramPreviewTheme>('auto');
  const [docIsDark, setDocIsDark] = useState<boolean>(
    () => typeof document !== 'undefined' && document.documentElement.classList.contains('dark')
  );
  const docIsDarkRef = useRef(docIsDark);
  const [failedPosterUrl, setFailedPosterUrl] = useState<string | null>(null);

  useEffect(() => {
    if (typeof document === 'undefined' || typeof MutationObserver === 'undefined') return;
    const root = document.documentElement;
    const syncFromDom = () => {
      const nextDark = root.classList.contains('dark');
      if (docIsDarkRef.current !== nextDark) {
        docIsDarkRef.current = nextDark;
        setDocIsDark(nextDark);
        setPreviewTheme('auto');
      }
    };
    syncFromDom();
    const observer = new MutationObserver(syncFromDom);
    observer.observe(root, { attributes: true, attributeFilter: ['class', 'data-theme'] });
    return () => observer.disconnect();
  }, []);

  const isDark = previewTheme === 'dark' ? true : previewTheme === 'light' ? false : docIsDark;
  const isBackdrop = posterStyle !== 'poster';

  const resolvedPosterUrl = useMemo<string | null>(
    () => resolvePreviewPosterUrl(isEmbyEvent, isBackdrop, scenarioKey, failedPosterUrl),
    [isEmbyEvent, isBackdrop, failedPosterUrl, scenarioKey]
  );

  const effectiveButtonRows = useMemo<PreviewInlineButton[][]>(
    () => resolveEffectiveButtonRows(showEmbyButtons, inlineButtons, isEmbyEvent),
    [showEmbyButtons, inlineButtons, isEmbyEvent]
  );

  const showTopPoster = Boolean(resolvedPosterUrl && isEmbyEvent);

  const renderedNodes = useMemo<ReactNode[]>(
    () =>
      parseTelegramPreviewNodes(htmlText, parseMode, {
        isDark,
        posterUrl: resolvedPosterUrl,
        renderedTopPoster: showTopPoster,
      }),
    [htmlText, parseMode, isDark, resolvedPosterUrl, showTopPoster]
  );

  return (
    <div
      className={`flex flex-col rounded-xl border transition-colors ${
        isDark ? 'border-[#1e2d26] bg-[#0f1713]' : 'border-[#cfe0d7] bg-[#e8f1ec]'
      } ${compact ? 'p-3' : 'p-3.5 sm:p-4'} ${className}`.trim()}
    >
      {showToolbar && (
        <TelegramPreviewToolbar
          device={device}
          onDeviceChange={setDevice}
          isDark={isDark}
          onToggleTheme={() => setPreviewTheme(isDark ? 'light' : 'dark')}
          isEmbyEvent={isEmbyEvent}
          isBackdrop={isBackdrop}
          onPosterStyleChange={onPosterStyleChange}
        />
      )}

      <div
        className={`w-full mx-auto my-auto py-1 space-y-1.5 transition-[max-width] duration-200 ${
          device === 'mobile' ? 'max-w-[300px]' : 'max-w-[392px]'
        }`}
      >
        <div
          className={`overflow-hidden rounded-[16px] rounded-tl-[5px] border transition-colors ${
            isDark
              ? 'border-white/[0.08] bg-[#182533] shadow-[0_8px_24px_rgba(0,0,0,0.34)]'
              : 'border-slate-900/[0.08] bg-white shadow-[0_8px_24px_rgba(30,64,115,0.10)]'
          }`}
        >
          {showTopPoster && resolvedPosterUrl && (
            <div
              className={`relative w-full overflow-hidden bg-slate-900 ${
                isBackdrop ? 'aspect-video' : 'h-[220px]'
              }`}
            >
              {!isBackdrop && (
                <img
                  src={resolvedPosterUrl}
                  alt=""
                  aria-hidden="true"
                  referrerPolicy="no-referrer"
                  className="pointer-events-none absolute inset-0 h-full w-full scale-110 object-cover opacity-65 blur-xl"
                />
              )}
              <img
                src={resolvedPosterUrl}
                alt="Emby 媒体封面预览"
                referrerPolicy="no-referrer"
                onError={() => setFailedPosterUrl(resolvedPosterUrl)}
                className={
                  isBackdrop
                    ? 'block h-full w-full object-cover'
                    : 'relative z-10 mx-auto block h-full w-auto max-w-full object-contain'
                }
              />
            </div>
          )}

          <div
            className={`px-3.5 py-2.5 text-[12.5px] leading-[1.5] space-y-2 ${
              isDark ? 'text-[#d8e5f2]' : 'text-[#243240]'
            }`}
          >
            {renderedNodes.length > 0 ? (
              renderedNodes
            ) : (
              <div className={`text-xs italic ${isDark ? 'text-[#8ea5bc]' : 'text-slate-600'}`}>
                模板内容为空
              </div>
            )}
            <div
              className={`flex items-center justify-end gap-1.5 pt-0.5 text-[10.5px] tabular-nums ${
                isDark ? 'text-[#8ea5bc]' : 'text-slate-600'
              }`}
            >
              <span>{parseMode === 'rich' ? 'Rich' : 'HTML'}</span>
              <span>·</span>
              <span>09:46</span>
            </div>
          </div>
        </div>

        <TelegramPreviewInlineKeyboard rows={effectiveButtonRows} isDark={isDark} />
      </div>
    </div>
  );
});
