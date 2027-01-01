import {
  Monitor,
  Moon,
  RectangleHorizontal,
  RectangleVertical,
  Smartphone,
  Sun,
} from 'lucide-react';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import type { TelegramPosterStyle, TelegramPreviewDevice } from './telegramPreviewHelpers';

interface TelegramPreviewToolbarProps {
  device: TelegramPreviewDevice;
  onDeviceChange: (next: TelegramPreviewDevice) => void;
  isDark: boolean;
  onToggleTheme: () => void;
  isEmbyEvent: boolean;
  isBackdrop: boolean;
  onPosterStyleChange?: (next: TelegramPosterStyle) => void;
}

export function TelegramPreviewToolbar({
  device,
  onDeviceChange,
  isDark,
  onToggleTheme,
  isEmbyEvent,
  isBackdrop,
  onPosterStyleChange,
}: TelegramPreviewToolbarProps) {
  const groupCls = `inline-flex items-center h-7 max-lg:h-10 rounded-lg border p-[2px] text-[11px] ${
    isDark
      ? 'border-white/10 bg-[#16221c]/90 text-zinc-300'
      : 'border-emerald-950/10 bg-white/80 text-zinc-600'
  }`;

  const activeBtnCls = isDark
    ? 'bg-white/15 text-[#ebecf0]'
    : 'bg-white text-slate-900 shadow-card';
  const inactiveBtnCls = 'opacity-75 hover:opacity-100';
  const baseBtnCls =
    'inline-flex items-center justify-center gap-1 h-full rounded-[6px] px-2 leading-none font-medium transition-colors';

  return (
    <div className="mb-2.5 shrink-0 flex flex-wrap items-center justify-between gap-1.5">
      <ToggleButtonGroup ariaLabel="预览设备宽度" className={groupCls}>
        <ToggleButton
          pressed={device === 'desktop'}
          onClick={() => onDeviceChange('desktop')}
          title="桌面端宽度预览"
          className={`${baseBtnCls} ${device === 'desktop' ? activeBtnCls : inactiveBtnCls}`}
        >
          <Monitor className="h-3 w-3" aria-hidden="true" />
          桌面
        </ToggleButton>
        <ToggleButton
          pressed={device === 'mobile'}
          onClick={() => onDeviceChange('mobile')}
          title="手机端 360px 预览"
          className={`${baseBtnCls} ${device === 'mobile' ? activeBtnCls : inactiveBtnCls}`}
        >
          <Smartphone className="h-3 w-3" aria-hidden="true" />
          手机
        </ToggleButton>
      </ToggleButtonGroup>

      <div className="flex items-center gap-1.5">
        {isEmbyEvent && onPosterStyleChange && (
          <ToggleButtonGroup ariaLabel="媒体封面比例" className={groupCls}>
            <ToggleButton
              pressed={isBackdrop}
              onClick={() => onPosterStyleChange('backdrop')}
              title="16:9 横版背景优先（全宽无黑边）"
              className={`${baseBtnCls} ${isBackdrop ? activeBtnCls : inactiveBtnCls}`}
            >
              <RectangleHorizontal className="h-3 w-3" aria-hidden="true" />
              横版
            </ToggleButton>
            <ToggleButton
              pressed={!isBackdrop}
              onClick={() => onPosterStyleChange('poster')}
              title="2:3 竖版海报优先"
              className={`${baseBtnCls} ${!isBackdrop ? activeBtnCls : inactiveBtnCls}`}
            >
              <RectangleVertical className="h-3 w-3" aria-hidden="true" />
              竖版
            </ToggleButton>
          </ToggleButtonGroup>
        )}
        <button
          type="button"
          onClick={onToggleTheme}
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
  );
}
