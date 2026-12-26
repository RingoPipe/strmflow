import {
  TELEGRAM_PARSE_MODES,
  TELEGRAM_TEMPLATE_PRESETS,
  type TelegramRenderMode,
} from '../telegram-templates/templateEngine';

export interface TelegramWorkbenchControlsProps {
  parseMode: TelegramRenderMode;
  activeModeHint: string;
  preset: string;
  presetDesc?: string;
  onParseModeChange: (mode: TelegramRenderMode) => void;
  onPresetChange: (presetId: string) => void;
}

export function TelegramWorkbenchControls({
  parseMode,
  activeModeHint,
  preset,
  presetDesc,
  onParseModeChange,
  onPresetChange,
}: TelegramWorkbenchControlsProps) {
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-border-subtle/80 pb-3">
        <div className="space-y-0.5 min-w-0">
          <div className="flex items-center gap-2">
            <h3 className="text-sm font-semibold text-ink-primary">消息模板与预览工作台</h3>
          </div>
          <p className="text-[11.5px] text-ink-muted">{activeModeHint}</p>
        </div>

        <div
          role="group"
          aria-label="Telegram 消息格式"
          className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-subtle p-0.5 shrink-0"
        >
          {TELEGRAM_PARSE_MODES.map((m) => {
            const active = parseMode === m.value;
            return (
              <button
                key={m.value}
                type="button"
                aria-pressed={active}
                onClick={() => onParseModeChange(m.value)}
                className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors whitespace-nowrap border ${
                  active
                    ? 'border-border-default bg-surface-card text-ink-primary shadow-2xs'
                    : 'border-transparent text-ink-secondary hover:text-ink-primary'
                }`}
              >
                {m.label}
              </button>
            );
          })}
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border-subtle/70 bg-surface-subtle/35 px-3 py-2">
        <div
          role="group"
          aria-label="基础预设"
          className="flex flex-wrap items-center gap-1.5 min-w-0"
        >
          <span className="text-[11px] font-medium text-ink-muted mr-1 whitespace-nowrap">
            基础预设
          </span>
          {TELEGRAM_TEMPLATE_PRESETS.map((item) => {
            const active = preset === item.id;
            return (
              <button
                key={item.id}
                type="button"
                title={item.desc}
                onClick={() => onPresetChange(item.id)}
                aria-pressed={active}
                className={`rounded-md px-2.5 py-1 text-[11.5px] font-medium transition-colors ${
                  active
                    ? 'bg-surface-card text-ink-primary border border-border-strong'
                    : 'border border-transparent text-ink-secondary hover:bg-surface-card/70 hover:text-ink-primary'
                }`}
              >
                {item.name}
              </button>
            );
          })}
        </div>
        <span className="text-[11px] text-ink-muted hidden xl:inline truncate max-w-xs">
          {presetDesc}
        </span>
      </div>
    </>
  );
}
