import { useEffect, useId, useState } from 'react';
import {
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  Loader2,
  RefreshCw,
} from 'lucide-react';
import { DisclosureButton, btnPrimaryCls } from '../UiPrimitives';

export const GCP_REQUIRED_APIS: {
  id: string;
  label: string;
  desc: string;
  optionalForOrg?: boolean;
}[] = [
  {
    id: 'cloudresourcemanager.googleapis.com',
    label: 'Cloud Resource Manager API',
    desc: '列举 / 新建 GCP 项目',
  },
  {
    id: 'iam.googleapis.com',
    label: 'IAM API',
    desc: '批量创建 / 删除 SA 及下载私钥',
  },
  {
    id: 'serviceusage.googleapis.com',
    label: 'Service Usage API',
    desc: '自动为新建子项目启用 Drive API',
  },
  {
    id: 'drive.googleapis.com',
    label: 'Google Drive API',
    desc: '共享盘授权与权限检测',
  },
  {
    id: 'cloudidentity.googleapis.com',
    label: 'Cloud Identity API',
    desc: '可选 · 域名组织群组自动拉人/清理',
    optionalForOrg: true,
  },
];

export function extractGcpProjectFromClientOrError(errorText = '', clientId = ''): string {
  const errMatch = errorText.match(/[?&]project=([a-zA-Z0-9_-]+)/);
  if (errMatch?.[1]) return errMatch[1];
  const cidMatch = clientId.trim().match(/^(\d+)-[a-zA-Z0-9_]+\.apps\.googleusercontent\.com/i);
  if (cidMatch?.[1]) return cidMatch[1];
  return '';
}

export function extractDisabledApiFromError(errorText = ''): string {
  const m = errorText.match(/\/apis\/api\/([a-z0-9.-]+)\//i);
  return m?.[1]?.toLowerCase() || '';
}

export function isGcpApiDisabledError(errorText = ''): boolean {
  const s = errorText.toLowerCase();
  return (
    s.includes('service_disabled') ||
    s.includes('尚未启用该 google cloud api') ||
    s.includes('console.developers.google.com/apis/api/') ||
    s.includes('has not been used in project')
  );
}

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
      className={`rounded-lg border px-3.5 py-2.5 text-xs ${
        mode === 'error'
          ? 'border-amber-300 dark:border-amber-700/80 bg-amber-50/75 dark:bg-amber-950/30 text-amber-900 dark:text-amber-100'
          : 'border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-200'
      }`}
    >
      <div className="flex items-center justify-between gap-2">
        <DisclosureButton
          expanded={expanded}
          controlsId={contentId}
          onClick={() => setExpanded((v) => !v)}
          className="flex items-center gap-1.5 text-left font-medium min-w-0 flex-1 rounded"
        >
          {expanded ? (
            <ChevronDown className="h-3.5 w-3.5 shrink-0 text-ink-muted" aria-hidden="true" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5 shrink-0 text-ink-muted" aria-hidden="true" />
          )}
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
            className="text-[11px] text-ink-muted hover:text-slate-800 dark:text-zinc-400 dark:hover:text-zinc-100 shrink-0"
          >
            收起
          </button>
        )}
      </div>

      {expanded && (
        <div
          id={contentId}
          className="mt-2.5 pt-2.5 border-t border-slate-200/80 dark:border-zinc-800 space-y-2.5"
        >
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
                  rel="noreferrer"
                  className={`group flex items-center justify-between gap-2 rounded-md border px-2.5 py-2 transition-colors ${
                    isFailed
                      ? 'border-red-300 dark:border-red-700 bg-red-50/90 dark:bg-red-950/50 hover:bg-red-100/80 dark:hover:bg-red-950/70'
                      : 'border-slate-200/90 dark:border-zinc-700/80 bg-slate-50/50 dark:bg-zinc-900/80 hover:border-blue-400 dark:hover:border-blue-600'
                  }`}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5 font-medium text-[11px] text-slate-800 dark:text-zinc-100">
                      <span className="truncate">{item.label}</span>
                      {isFailed && (
                        <span className="shrink-0 rounded bg-red-600 px-1.5 py-0.5 text-[10px] font-semibold text-white">
                          本次缺失
                        </span>
                      )}
                      {!isFailed && item.optionalForOrg && (
                        <span className="shrink-0 rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-ink-muted">
                          {highlightOrgGroup ? '群组必开' : '群组可选'}
                        </span>
                      )}
                    </div>
                    <div className="text-[10px] text-ink-muted truncate">{item.desc}</div>
                  </div>
                  <span className="inline-flex items-center gap-1 shrink-0 text-[11px] font-medium text-blue-600 dark:text-blue-400 group-hover:underline">
                    去启用 <ExternalLink className="h-3 w-3" />
                  </span>
                </a>
              );
            })}
          </div>

          {onRetry && (
            <div className="flex items-center justify-end gap-2 pt-0.5">
              <button type="button" disabled={retrying} onClick={onRetry} className={btnPrimaryCls}>
                {retrying ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <RefreshCw className="h-3.5 w-3.5" />
                )}
                我已开启，重新读取 GCP 项目
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
