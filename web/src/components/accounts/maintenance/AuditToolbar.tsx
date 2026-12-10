import type { AccountAuditResp } from '../../../types';
import { ToggleButton, ToggleButtonGroup } from '../../UiPrimitives';
import { getAuditFilterTabs, type AuditCleanupMode, type AuditFilterMode } from './auditHelpers';

interface AuditToolbarProps {
  audit: AccountAuditResp;
  poolId: string;
  filterMode: AuditFilterMode;
  cleanupMode: AuditCleanupMode;
  onFilterModeChange: (mode: AuditFilterMode) => void;
  onCleanupModeChange: (mode: AuditCleanupMode) => void;
  onSelectAllDead: () => void;
  onClearSelection: () => void;
}

export function AuditToolbar({
  audit,
  poolId,
  filterMode,
  cleanupMode,
  onFilterModeChange,
  onCleanupModeChange,
  onSelectAllDead,
  onClearSelection,
}: AuditToolbarProps) {
  const tabs = getAuditFilterTabs(audit);

  return (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <ToggleButtonGroup
          ariaLabel="体检结果筛选"
          className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5"
        >
          {tabs.map((tab) => (
            <ToggleButton
              key={tab.key}
              pressed={filterMode === tab.key}
              onClick={() => onFilterModeChange(tab.key)}
              className={`rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                filterMode === tab.key
                  ? 'bg-blue-600 text-white'
                  : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
              }`}
            >
              {tab.label} <span className="tabular-nums opacity-80">{tab.cnt}</span>
            </ToggleButton>
          ))}
        </ToggleButtonGroup>

        <button
          type="button"
          onClick={onSelectAllDead}
          className="text-blue-600 hover:underline dark:text-blue-400"
        >
          全选确定失效
        </button>
        <span className="text-ink-subtle">|</span>
        <button
          type="button"
          onClick={onClearSelection}
          className="text-ink-muted hover:underline dark:text-zinc-400"
        >
          清空勾选
        </button>
      </div>

      {poolId && (
        <div className="inline-flex items-center gap-2">
          <span className="text-ink-muted">清理方式：</span>
          <select
            aria-label="清理方式"
            value={cleanupMode}
            onChange={(e) => onCleanupModeChange(e.target.value as AuditCleanupMode)}
            className="h-7 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-700 dark:text-zinc-200 focus:border-blue-600 focus:outline-none"
          >
            <option value="remove_from_pool">仅从本号池移出（保留本地账号）</option>
            <option value="delete_accounts">从号池移出并彻底删除本地账号</option>
          </select>
        </div>
      )}
    </div>
  );
}
