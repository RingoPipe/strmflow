import { type ReactNode, memo, useEffect, useMemo, useState } from 'react';
import {
  ArrowUpRight,
  Monitor,
  Moon,
  RectangleHorizontal,
  RectangleVertical,
  Smartphone,
  Sun,
} from 'lucide-react';
import { ToggleButton, ToggleButtonGroup } from '../ui/ToggleButtonGroup';
import type { PreviewInlineButton, TelegramRenderMode } from './telegram-templates/templateEngine';
import {
  renderDomNode,
  splitStandardParagraphs,
  type RenderCtx,
} from './telegram-preview/renderTelegramDom';
import {
  FRIEREN_BACKDROP_DATA_URI,
  FRIEREN_POSTER_DATA_URI,
  SUZUME_BACKDROP_DATA_URI,
  SUZUME_POSTER_DATA_URI,
} from './telegramPreviewPlaceholders';

export type TelegramPreviewDevice = 'desktop' | 'mobile';
export type TelegramPreviewTheme = 'auto' | 'dark' | 'light';
export type TelegramPosterStyle = 'backdrop' | 'poster';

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
  const [failedPosterUrl, setFailedPosterUrl] = useState<string | null>(null);

  useEffect(() => {
    if (typeof document === 'undefined' || typeof MutationObserver === 'undefined') return;
    const root = document.documentElement;
    const syncFromDom = () => {
      const nextDark = root.classList.contains('dark');
      setDocIsDark((prev) => {
        if (prev !== nextDark) {
          setPreviewTheme('auto');
        }
        return nextDark;
      });
    };
    syncFromDom();
    const observer = new MutationObserver(syncFromDom);
    observer.observe(root, { attributes: true, attributeFilter: ['class', 'data-theme'] });
    return () => observer.disconnect();
  }, []);

  const isDark = previewTheme === 'dark' ? true : previewTheme === 'light' ? false : docIsDark;
  const isBackdrop = posterStyle !== 'poster';

  const resolvedPosterUrl = useMemo<string | null>(() => {
    if (!isEmbyEvent) return null;
    const candidate =
      scenarioKey === 'movie'
        ? isBackdrop
          ? SUZUME_BACKDROP_DATA_URI
          : SUZUME_POSTER_DATA_URI
        : isBackdrop
          ? FRIEREN_BACKDROP_DATA_URI
          : FRIEREN_POSTER_DATA_URI;
    return failedPosterUrl === candidate ? null : candidate;
  }, [isEmbyEvent, isBackdrop, failedPosterUrl, scenarioKey]);

  const effectiveButtonRows = useMemo<PreviewInlineButton[][]>(() => {
    if (!showEmbyButtons) return [];
    if (inlineButtons !== undefined) return inlineButtons;
    if (!isEmbyEvent) return [];
    return [
      [{ text: '▶️ 在 Emby 中播放', url: '#', style: 'primary' }],
      [
        { text: '🎬 TMDB', url: '#', style: '' },
        { text: '🎞️ IMDb', url: '#', style: '' },
      ],
    ];
  }, [showEmbyButtons, inlineButtons, isEmbyEvent]);

  const showTopPoster = Boolean(resolvedPosterUrl && isEmbyEvent);

  const renderedNodes = useMemo<ReactNode[]>(() => {
    const prepared = parseMode === 'standard' ? splitStandardParagraphs(htmlText) : htmlText.trim();
    if (!prepared) return [];
    const parser = new DOMParser();
    const doc = parser.parseFromString(prepared, 'text/html');
    const ctx: RenderCtx = {
      isDark,
      posterUrl: resolvedPosterUrl,
      renderedTopPoster: showTopPoster,
    };
    const nodes: ReactNode[] = [];
    doc.body.childNodes.forEach((child, idx) => {
      const rendered = renderDomNode(child, `root-${idx}`, ctx, parseMode === 'standard');
      if (
        rendered !== null &&
        rendered !== undefined &&
        rendered !== false &&
        !(typeof rendered === 'string' && rendered.trim() === '')
      ) {
        nodes.push(rendered);
      }
    });
    return nodes;
  }, [htmlText, parseMode, isDark, resolvedPosterUrl, showTopPoster]);

  return (
    <div
      className={`flex flex-col rounded-xl border transition-colors ${
        isDark ? 'border-[#1e2d26] bg-[#0f1713]' : 'border-[#cfe0d7] bg-[#e8f1ec]'
      } ${compact ? 'p-3' : 'p-3.5 sm:p-4'} ${className}`.trim()}
    >
      {showToolbar && (
        <div className="mb-2.5 shrink-0 flex flex-wrap items-center justify-between gap-1.5">
          <ToggleButtonGroup
            ariaLabel="预览设备宽度"
            className={`inline-flex items-center rounded-lg border p-0.5 text-[11px] ${
              isDark
                ? 'border-white/10 bg-[#16221c]/90 text-zinc-300'
                : 'border-emerald-950/10 bg-white/80 text-zinc-600'
            }`}
          >
            <ToggleButton
              pressed={device === 'desktop'}
              onClick={() => setDevice('desktop')}
              title="桌面端宽度预览"
              className={`inline-flex min-h-[24px] items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
                device === 'desktop'
                  ? isDark
                    ? 'bg-white/15 text-[#ebecf0]'
                    : 'bg-white text-slate-900 shadow-2xs'
                  : 'opacity-75 hover:opacity-100'
              }`}
            >
              <Monitor className="h-3 w-3" aria-hidden="true" />
              桌面
            </ToggleButton>
            <ToggleButton
              pressed={device === 'mobile'}
              onClick={() => setDevice('mobile')}
              title="手机端 360px 预览"
              className={`inline-flex min-h-[24px] items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
                device === 'mobile'
                  ? isDark
                    ? 'bg-white/15 text-[#ebecf0]'
                    : 'bg-white text-slate-900 shadow-2xs'
                  : 'opacity-75 hover:opacity-100'
              }`}
            >
              <Smartphone className="h-3 w-3" aria-hidden="true" />
              手机
            </ToggleButton>
          </ToggleButtonGroup>

          <div className="flex items-center gap-1.5">
            {isEmbyEvent && onPosterStyleChange && (
              <ToggleButtonGroup
                ariaLabel="媒体封面比例"
                className={`inline-flex items-center rounded-lg border p-0.5 text-[11px] ${
                  isDark
                    ? 'border-white/10 bg-[#16221c]/90 text-zinc-300'
                    : 'border-emerald-950/10 bg-white/80 text-zinc-600'
                }`}
              >
                <ToggleButton
                  pressed={isBackdrop}
                  onClick={() => onPosterStyleChange('backdrop')}
                  title="16:9 横版背景优先（全宽无黑边）"
                  className={`inline-flex min-h-[24px] items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
                    isBackdrop
                      ? isDark
                        ? 'bg-white/15 text-[#ebecf0]'
                        : 'bg-white text-slate-900 shadow-2xs'
                      : 'opacity-75 hover:opacity-100'
                  }`}
                >
                  <RectangleHorizontal className="h-3 w-3" aria-hidden="true" />
                  横版
                </ToggleButton>
                <ToggleButton
                  pressed={!isBackdrop}
                  onClick={() => onPosterStyleChange('poster')}
                  title="2:3 竖版海报优先"
                  className={`inline-flex min-h-[24px] items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
                    !isBackdrop
                      ? isDark
                        ? 'bg-white/15 text-[#ebecf0]'
                        : 'bg-white text-slate-900 shadow-2xs'
                      : 'opacity-75 hover:opacity-100'
                  }`}
                >
                  <RectangleVertical className="h-3 w-3" aria-hidden="true" />
                  竖版
                </ToggleButton>
              </ToggleButtonGroup>
            )}
            <button
              type="button"
              onClick={() => setPreviewTheme(isDark ? 'light' : 'dark')}
              title={isDark ? '切换为 Telegram 浅色气泡' : '切换为 Telegram 暗色气泡'}
              aria-label={isDark ? '切换浅色气泡' : '切换暗色气泡'}
              className={`inline-flex h-6 w-6 min-h-[24px] min-w-[24px] items-center justify-center rounded-lg border transition-colors ${
                isDark
                  ? 'border-white/10 bg-[#16221c]/90 text-amber-300 hover:bg-[#1e2f26]'
                  : 'border-emerald-950/10 bg-white/80 text-zinc-600 hover:bg-white'
              }`}
            >
              {isDark ? (
                <Sun className="h-3.5 w-3.5" aria-hidden="true" />
              ) : (
                <Moon className="h-3.5 w-3.5" aria-hidden="true" />
              )}
            </button>
          </div>
        </div>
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

        {effectiveButtonRows.length > 0 && (
          <div className="space-y-1.5">
            {effectiveButtonRows.map((row, rowIdx) => (
              <div
                key={`kb-row-${rowIdx}`}
                className="grid gap-1.5"
                style={{ gridTemplateColumns: `repeat(${row.length}, minmax(0, 1fr))` }}
              >
                {row.map((btn, btnIdx) => {
                  const styleKey = (btn.style ?? '').trim().toLowerCase();
                  const colorCls =
                    styleKey === 'primary'
                      ? isDark
                        ? 'border border-[#34d399]/35 bg-[#1b3a2e]/90 text-emerald-100'
                        : 'border border-surface-success-solid bg-surface-success-solid text-white'
                      : styleKey === 'success'
                        ? isDark
                          ? 'border border-emerald-400/30 bg-emerald-700/85 text-emerald-50'
                          : 'border border-surface-success-solid bg-surface-success-solid text-white'
                        : styleKey === 'danger'
                          ? isDark
                            ? 'border border-rose-400/30 bg-rose-700/85 text-rose-50'
                            : 'border border-surface-danger-solid bg-surface-danger-solid text-white'
                          : isDark
                            ? 'border border-white/[0.08] bg-[#1d2c3d]/90 text-[#dbe8f5]'
                            : 'border border-slate-900/[0.08] bg-white/85 text-slate-700';
                  return (
                    <div
                      key={`kb-btn-${rowIdx}-${btnIdx}`}
                      title={btn.url}
                      className={`relative truncate rounded-[11px] px-3 py-1.5 pr-6 text-center text-[11.5px] font-medium backdrop-blur-xs transition-colors ${colorCls}`}
                    >
                      <span className="truncate">{btn.text}</span>
                      <ArrowUpRight className="absolute right-2 top-2 h-3 w-3 opacity-65" />
                    </div>
                  );
                })}
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
});
