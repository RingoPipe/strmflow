import { Film, MessageSquare } from 'lucide-react';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import type { WeChatPreviewTab } from './constants';

export interface WeChatMessagePreviewProps {
  msgType: string;
  previewTab: WeChatPreviewTab;
  onPreviewTabChange: (tab: WeChatPreviewTab) => void;
}

export function WeChatMessagePreview({
  msgType,
  previewTab,
  onPreviewTabChange,
}: WeChatMessagePreviewProps) {
  const showNewsCard = msgType === 'news' || (msgType === 'auto' && previewTab === 'emby');

  return (
    <div className="space-y-2 min-w-0">
      <div className="flex items-center justify-between gap-2 text-xs font-medium text-ink-muted">
        <span className="inline-flex items-center gap-1.5">
          <MessageSquare
            className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400"
            aria-hidden="true"
          />
          企业微信效果预览
        </span>
        <ToggleButtonGroup
          ariaLabel="企业微信预览场景"
          className="inline-flex rounded-md border border-border-subtle bg-surface-canvas p-0.5"
        >
          <ToggleButton
            pressed={previewTab === 'emby'}
            onClick={() => onPreviewTabChange('emby')}
            className={`rounded px-2 py-0.5 text-[11px] font-medium transition-colors ${
              previewTab === 'emby'
                ? 'bg-surface-card text-ink-primary shadow-2xs'
                : 'text-ink-muted hover:text-ink-primary'
            }`}
          >
            Emby 入库
          </ToggleButton>
          <ToggleButton
            pressed={previewTab === 'sync'}
            onClick={() => onPreviewTabChange('sync')}
            className={`rounded px-2 py-0.5 text-[11px] font-medium transition-colors ${
              previewTab === 'sync'
                ? 'bg-surface-card text-ink-primary shadow-2xs'
                : 'text-ink-muted hover:text-ink-primary'
            }`}
          >
            同步播报
          </ToggleButton>
        </ToggleButtonGroup>
      </div>

      <div className="rounded-xl border border-border-subtle bg-surface-canvas p-3.5">
        <div className="overflow-hidden rounded-xl border border-border-subtle bg-surface-card shadow-xs">
          {msgType === 'text' ? (
            <pre className="px-3.5 py-3 text-xs leading-relaxed whitespace-pre-wrap font-sans text-ink-secondary">
              {previewTab === 'emby'
                ? '📺 葬送的芙莉莲 S01 E09-E12 · 新入库\n媒体库：动漫番剧 · 剧集\n评分：8.9/10 · 质量：WEB-DL 1080p · 制作组：NC-Raws\n🕒 2026-12-15 09:46:08 · Emby'
                : '⚡ 实时同步 · Aniup\n模式：实时监听 · 耗时：12ms\n统计：+2 STRM / 元数据 +1\n+ S04E05.strm\n+ S04E06.strm\n🕒 2026-12-15 09:46:08 · StrmFlow'}
            </pre>
          ) : showNewsCard ? (
            <>
              <div className="flex items-end justify-between bg-zinc-900 border-b-2 border-emerald-500/80 px-3.5 py-5 text-white">
                <div className="min-w-0">
                  <div className="text-[10px] uppercase tracking-wider text-white/70">
                    WeCom News Card
                  </div>
                  <div className="truncate text-xs font-semibold">
                    {previewTab === 'emby'
                      ? '📺 葬送的芙莉莲 S01 E09-E12 · 新入库'
                      : '📦 同步完成 · Aniup'}
                  </div>
                </div>
                <Film className="h-7 w-7 text-white/60 shrink-0" aria-hidden="true" />
              </div>
              <div className="px-3.5 py-2.5 text-xs text-ink-secondary space-y-1">
                <div className="font-semibold text-ink-primary">
                  {previewTab === 'emby'
                    ? '📺 葬送的芙莉莲 S01 E09-E12 · 新入库'
                    : '📦 同步完成 · Aniup'}
                </div>
                <div className="text-[11.5px] leading-relaxed text-ink-muted">
                  {previewTab === 'emby'
                    ? '类型：剧集 · 评分：8.9/10 · 媒体库：动漫番剧\n打倒魔王之后，寿命漫长的精灵魔法使芙莉莲踏上新的旅途。'
                    : '模式：全量同步 · 耗时：1.8s · 统计：+6 STRM / -2 STRM'}
                </div>
              </div>
            </>
          ) : (
            <div className="px-3.5 py-3 text-xs leading-relaxed space-y-1.5 text-ink-secondary">
              <div className="font-semibold text-ink-primary">
                {previewTab === 'emby'
                  ? '📺 葬送的芙莉莲 S01 E09-E12 · 新入库'
                  : '⚡ 实时同步 · Aniup'}
              </div>
              <div className="border-l-2 border-emerald-500/70 pl-2.5 space-y-0.5 text-[11.5px]">
                {previewTab === 'emby' ? (
                  <>
                    <div>
                      ⭐ 评分：
                      <span className="font-medium text-ink-success">8.9/10</span> · 📂 分类：剧集
                    </div>
                    <div>🗂️ 媒体库：动漫番剧 · 🎬 TMDB：209867</div>
                  </>
                ) : (
                  <>
                    <div>
                      模式：<strong>实时监听</strong> · 耗时：
                      <span className="text-ink-success">12ms</span>
                    </div>
                    <div>
                      统计：
                      <span className="text-ink-success">+2 STRM / 元数据 +1</span>
                    </div>
                  </>
                )}
              </div>
              {previewTab === 'sync' && (
                <div className="pt-0.5 text-[11.5px] space-y-0.5">
                  <div className="font-medium text-ink-primary">
                    📁 葬送的芙莉莲 (2023) / Season 4
                  </div>
                  <div className="font-mono text-[11px] pl-2 text-ink-success">+ S04E05.strm</div>
                  <div className="font-mono text-[11px] pl-2 text-ink-success">+ S04E06.strm</div>
                </div>
              )}
              <div className="pt-1 text-[10.5px] text-ink-muted">
                🕒 2026-12-15 09:46:08 · StrmFlow
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
