import { FolderPlus, RotateCcw, Send } from 'lucide-react';
import { btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';
import type { TelegramScenarioSpec } from '../telegramTemplateHelpers';

export interface StudioModalFooterProps {
  scenarios: TelegramScenarioSpec[];
  testingScenario: string;
  busy?: boolean;
  canSaveAsTemplate: boolean;
  showSaveAsBar: boolean;
  applyDisabled: boolean;
  onSendTest: (scenarioKey: string) => void;
  onOpenSaveAsBar: () => void;
  onResetCurrent: () => void;
  onRequestClose: () => void;
  onSave: () => void;
}

export function StudioModalFooter({
  scenarios,
  testingScenario,
  busy = false,
  canSaveAsTemplate,
  showSaveAsBar,
  applyDisabled,
  onSendTest,
  onOpenSaveAsBar,
  onResetCurrent,
  onRequestClose,
  onSave,
}: StudioModalFooterProps) {
  const isBusy = busy || testingScenario !== '';

  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        {scenarios.map((sc) => (
          <button
            key={sc.key}
            type="button"
            disabled={isBusy}
            aria-busy={testingScenario === sc.key}
            onClick={() => onSendTest(sc.key)}
            className={btnSecondaryCls}
          >
            <Send className="h-3.5 w-3.5" aria-hidden="true" />
            {testingScenario === sc.key ? '发送中...' : `测试 · ${sc.label}`}
          </button>
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {canSaveAsTemplate && !showSaveAsBar && (
          <button
            type="button"
            disabled={isBusy}
            onClick={onOpenSaveAsBar}
            className="inline-flex items-center gap-1.5 rounded-lg border border-border-subtle bg-surface-card px-2.5 py-1.5 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary disabled:opacity-50 transition-colors"
          >
            <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />
            另存为模板
          </button>
        )}
        <button
          type="button"
          disabled={isBusy}
          onClick={onResetCurrent}
          className="inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-ink-muted hover:bg-surface-subtle hover:text-ink-primary disabled:opacity-50 transition-colors"
        >
          <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
          恢复预设
        </button>
        <button
          type="button"
          disabled={isBusy}
          onClick={onRequestClose}
          className={btnSecondaryCls}
        >
          取消
        </button>
        <button
          type="button"
          disabled={applyDisabled || isBusy}
          onClick={onSave}
          className={btnPrimaryCls}
        >
          应用模板
        </button>
      </div>
    </>
  );
}
