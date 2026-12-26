import { useEffect, useId, useState } from 'react';
import { AlertTriangle, ExternalLink, Loader2, RefreshCw } from 'lucide-react';
import { CollapsiblePanel, DisclosureChevron } from '../ui/CollapsiblePanel';
import { DisclosureButton } from '../ui/DisclosureButton';
import { btnPrimaryCls } from '../ui/styles';
import {
  GCP_REQUIRED_APIS,
  extractDisabledApiFromError,
  extractGcpProjectFromClientOrError,
} from './gcpApiHelpers';

/**
 * Reusable quick-jump panel showing clickable Google Cloud Console enable links for
 * the OAuth Client's host GCP project (extracted from error URL or Client ID prefix).
 */
export function GcpApiEnableCard({
  mode,
  errorText = '',
  clientId = '',
  highlightOrgGroup = false,
  defaultExpanded = false,
  onRetry,
  retrying = false,
  onDismiss,
}: {
  mode: 'error' | 'proactive';
  errorText?: string;
  clientId?: string;
  highlightOrgGroup?: boolean;
  defaultExpanded?: boolean;
  onRetry?: () => void;
  retrying?: boolean;
  onDismiss?: () => void;
}) {
  const [expanded, setExpanded] = useState(mode === 'error' || defaultExpanded);

  useEffect(() => {
    if (mode === 'error') {
      setExpanded(true);
    }
  }, [mode, errorText]);

  const projectNum = extractGcpProjectFromClientOrError(errorText, clientId);
  const failedApi = extractDisabledApiFromError(errorText);
  const buildUrl = (apiId: string) =>
    projectNum
      ? `https://console.developers.google.com/apis/api/${apiId}/overview?project=${encodeURIComponent(projectNum)}`
      : `https://console.developers.google.com/apis/library/${apiId}`;
  const contentId = useId();

  return (
    <div
      role={mode === 'error' ? 'alert' : undefined}
      className={`rounded-lg border px-3.5 py-2.5 text-xs ${
        mode === 'error'
          ? 'border-border-warning bg-surface-warning/80 text-ink-warning'
          : 'border-border-default bg-surface-card text-ink-secondary'
      }`}
    >
      <div className="flex items-center justify-between gap-2">
        <DisclosureButton
          expanded={expanded}
          controlsId={contentId}
          onClick={() => setExpanded((v) => !v)}
          className="flex items-center gap-1.5 text-left font-medium min-w-0 flex-1 rounded"
        >
          <DisclosureChevron expanded={expanded} sizeCls="h-3.5 w-3.5" className="text-ink-muted" />
          {mode === 'error' && (
            <AlertTriangle
              className="h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400"
              aria-hidden="true"
            />
          )}
          <span className="truncate">
            {mode === 'error'
              ? `宿主 GCP 项目${projectNum ? `（${projectNum}）` : ''}尚未启用所需 API`
              : `宿主 GCP 项目 API 检查${projectNum ? `（${projectNum}）` : ''}`}
          </span>
        </DisclosureButton>
        {onDismiss && (
          <button
            type="button"
            onClick={onDismiss}
            className="text-[11px] text-ink-muted hover:text-ink-primary shrink-0"
          >
            收起
          </button>
        )}
      </div>

      <CollapsiblePanel open={expanded} id={contentId}>
        <div className="mt-2.5 pt-2.5 border-t border-border-subtle space-y-2.5">
          <div className="text-[11px] text-ink-muted leading-relaxed">
            {mode === 'error'
              ? '请先在客户端宿主项目控制台开启下列 API（无需重新 OAuth 授权，开启后约 1 分钟可重试）：'
              : '首次使用前需在宿主 GCP 项目手动启用以下 API，后续自动新建的子项目会自动开启：'}
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
            {GCP_REQUIRED_APIS.map((item) => {
              const isFailed = failedApi === item.id;
              return (
                <a
                  key={item.id}
                  href={buildUrl(item.id)}
                  target="_blank"
                  rel="noopener noreferrer"
                  className={`group flex items-center justify-between gap-2 rounded-md border px-2.5 py-2 transition-colors ${
                    isFailed
                      ? 'border-border-danger bg-surface-danger hover:bg-surface-danger-hover'
                      : 'border-border-default bg-surface-subtle/50 hover:border-border-strong'
                  }`}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5 font-medium text-[11px] text-ink-primary">
                      <span className="truncate">{item.label}</span>
                      {isFailed && (
                        <span className="shrink-0 rounded bg-red-600 px-1.5 py-0.5 text-[10px] font-semibold text-white">
                          本次缺失
                        </span>
                      )}
                      {!isFailed && item.optionalForOrg && (
                        <span className="shrink-0 rounded bg-surface-subtle px-1.5 py-0.5 text-[10px] text-ink-muted">
                          {highlightOrgGroup ? '群组必开' : '群组可选'}
                        </span>
                      )}
                    </div>
                    <div className="text-[10px] text-ink-muted truncate">{item.desc}</div>
                  </div>
                  <span className="inline-flex items-center gap-1 shrink-0 text-[11px] font-medium text-ink-info group-hover:underline">
                    去启用 <ExternalLink className="h-3 w-3" aria-hidden="true" />
                  </span>
                </a>
              );
            })}
          </div>

          {onRetry && (
            <div className="flex items-center justify-end gap-2 pt-0.5">
              <button
                type="button"
                disabled={retrying}
                aria-busy={retrying || undefined}
                onClick={onRetry}
                className={btnPrimaryCls}
              >
                {retrying ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                我已开启，重新读取 GCP 项目
              </button>
            </div>
          )}
        </div>
      </CollapsiblePanel>
    </div>
  );
}
