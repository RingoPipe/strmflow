import { Modal } from '../../ui/Modal';
import type { RuleEvalReport } from '../../../types/mediaCatalog';

interface RulePreviewModalProps {
  report: RuleEvalReport | null;
  onClose: () => void;
}

export function RulePreviewModal({ report, onClose }: RulePreviewModalProps) {
  const errors = Array.isArray(report?.errors) ? report.errors : [];
  const candidates = Array.isArray(report?.candidates) ? report.candidates : [];

  return (
    <Modal
      open={report !== null}
      title={`模拟演练结果：${report?.rule_name ?? ''}`}
      widthCls="max-w-xl"
      onClose={onClose}
      footer={
        <button
          type="button"
          onClick={onClose}
          className="sf-btn-primary rounded-lg border px-4 py-1.5 text-xs font-semibold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
        >
          关闭
        </button>
      }
    >
      {report && (
        <div className="space-y-3 text-xs">
          <div className="text-ink-secondary">
            共命中 <strong className="text-ink-primary tabular-nums">{report.matched_count}</strong>{' '}
            项可归档媒体（演练模式未改动网盘和本地文件）。
          </div>
          {errors.length > 0 && (
            <div
              role="alert"
              className="rounded-xl border border-border-danger bg-surface-danger p-3 space-y-1 text-ink-danger"
            >
              <div className="font-semibold">演练警告（{errors.length}）</div>
              <ul className="list-disc pl-4 space-y-0.5">
                {errors.map((err, idx) => (
                  <li key={`${idx}-${err}`}>{err}</li>
                ))}
              </ul>
            </div>
          )}
          {candidates.length === 0 ? (
            <div className="rounded-xl border border-dashed border-border-default p-6 text-center text-ink-muted">
              当前暂无满足完结与多版本齐集条件的条目
            </div>
          ) : (
            <ul className="divide-y divide-border-subtle rounded-xl border border-border-default bg-surface-subtle/40 overflow-hidden">
              {candidates.map((c) => (
                <li key={c.item_key} className="px-3 py-2.5 space-y-1">
                  <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                    <span className="font-medium text-ink-primary break-words">{c.title}</span>
                    {c.requires_approval && (
                      <span className="shrink-0 rounded border border-border-warning bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning">
                        降级审批
                      </span>
                    )}
                    {!c.requires_approval && c.has_connector_cluster && (
                      <span className="shrink-0 rounded border border-border-badge bg-surface-badge px-1.5 py-0.5 text-[10px] font-medium text-ink-badge">
                        同源合并
                      </span>
                    )}
                  </div>
                  {c.summary && (
                    <div className="text-[11px] leading-relaxed text-ink-muted break-words">
                      {c.summary}
                    </div>
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </Modal>
  );
}
