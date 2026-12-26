import { AlertCircle, AlertTriangle } from 'lucide-react';
import type { TelegramTemplateDiagnostic } from '../../../api/integrations';

export interface TemplateDiagnosticsBarProps {
  validationError: string;
  activeErrors: TelegramTemplateDiagnostic[];
  activeWarnings: TelegramTemplateDiagnostic[];
  onJumpToLine: (line: number) => void;
}

export function TemplateDiagnosticsBar({
  validationError,
  activeErrors,
  activeWarnings,
  onJumpToLine,
}: TemplateDiagnosticsBarProps) {
  if (!validationError && activeErrors.length === 0 && activeWarnings.length === 0) {
    return null;
  }

  return (
    <div
      role="region"
      aria-label="模板诊断信息"
      className="shrink-0 border-t border-border-subtle bg-surface-subtle/50 px-4 py-2 text-xs"
    >
      {validationError ? (
        <div className="flex items-center gap-1.5 text-ink-warning">
          <AlertTriangle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>校验服务暂不可用：{validationError}</span>
        </div>
      ) : activeErrors.length > 0 ? (
        <div className="space-y-1 max-h-28 overflow-y-auto">
          {activeErrors.map((err, idx) => (
            <button
              key={idx}
              type="button"
              onClick={() => onJumpToLine(err.line)}
              className="flex w-full min-h-6 items-center gap-1.5 text-left text-ink-danger hover:underline"
            >
              <AlertCircle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span className="tabular-nums">
                第 {err.line} 行第 {err.column} 列：{err.message}
              </span>
            </button>
          ))}
        </div>
      ) : (
        <div className="space-y-0.5 max-h-20 overflow-y-auto">
          {activeWarnings.map((w, idx) => (
            <button
              key={idx}
              type="button"
              onClick={() => onJumpToLine(w.line)}
              className="flex w-full min-h-6 items-center gap-1.5 text-left text-[11px] text-ink-warning hover:underline"
            >
              <AlertTriangle className="h-3 w-3 shrink-0" aria-hidden="true" />
              <span className="tabular-nums">
                第 {w.line} 行提示：{w.message}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
