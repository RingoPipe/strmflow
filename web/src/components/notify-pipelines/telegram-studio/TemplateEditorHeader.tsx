import { AlertCircle, AlertTriangle, CheckCircle2, RefreshCw } from 'lucide-react';

export interface TemplateEditorHeaderProps {
  label: string;
  validating: boolean;
  validationError: string;
  errorCount: number;
  charCount: number;
}

export function TemplateEditorHeader({
  label,
  validating,
  validationError,
  errorCount,
  charCount,
}: TemplateEditorHeaderProps) {
  return (
    <div className="h-[42px] shrink-0 flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/30 px-4 text-xs">
      <div className="flex items-center gap-2.5 min-w-0">
        <span className="font-medium text-ink-secondary truncate">{label}</span>
        <span className="shrink-0 text-[11px] text-ink-muted">Tab 切换焦点 · Ctrl+] 缩进</span>
      </div>
      <div className="flex items-center gap-2.5 shrink-0">
        <div
          role={validationError ? 'alert' : 'status'}
          aria-live={validationError ? 'assertive' : 'polite'}
          aria-atomic="true"
          className="inline-flex items-center"
        >
          {validating ? (
            <span className="inline-flex items-center gap-1.5 text-[11px] text-ink-muted">
              <RefreshCw className="h-3 w-3 animate-spin" aria-hidden="true" />
              校验中…
            </span>
          ) : validationError ? (
            <span className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-warning">
              <AlertTriangle className="h-3 w-3 shrink-0" aria-hidden="true" />
              校验暂不可用
            </span>
          ) : errorCount > 0 ? (
            <span className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-danger">
              <AlertCircle className="h-3 w-3 shrink-0" aria-hidden="true" />
              {errorCount} 处语法错误
            </span>
          ) : (
            <span className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-success">
              <CheckCircle2 className="h-3 w-3 shrink-0" aria-hidden="true" />
              语法检测通过
            </span>
          )}
        </div>
        <span className="text-[11px] text-ink-muted tabular-nums">{charCount} 字符</span>
      </div>
    </div>
  );
}
