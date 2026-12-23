import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import type { TelegramScenarioSpec } from '../telegramTemplateHelpers';

export interface StudioPreviewHeaderProps {
  previewCodeTab: 'standard' | 'rich';
  scenarios: TelegramScenarioSpec[];
  activeScenarioKey: string;
  onSelectScenario: (key: string) => void;
}

export function StudioPreviewHeader({
  previewCodeTab,
  scenarios,
  activeScenarioKey,
  onSelectScenario,
}: StudioPreviewHeaderProps) {
  return (
    <div className="h-[42px] shrink-0 flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/30 px-4">
      <ToggleButtonGroup
        ariaLabel="预览场景"
        className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-canvas p-0.5"
      >
        {scenarios.map((sc) => (
          <ToggleButton
            key={sc.key}
            pressed={activeScenarioKey === sc.key}
            onClick={() => onSelectScenario(sc.key)}
            className={`inline-flex min-h-[26px] items-center rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
              activeScenarioKey === sc.key
                ? 'bg-surface-card text-ink-primary shadow-2xs'
                : 'text-ink-muted hover:text-ink-primary'
            }`}
          >
            {sc.label}
          </ToggleButton>
        ))}
      </ToggleButtonGroup>
      <span className="text-[11px] font-medium text-ink-muted">
        {previewCodeTab === 'rich' ? 'Telegram Rich 预览' : '普通消息 HTML 预览'}
      </span>
    </div>
  );
}
