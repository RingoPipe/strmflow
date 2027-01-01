import { Bug } from 'lucide-react';
import type { LogLevelStatus } from '../../../api/logs';
import { FilterSelect, SearchField } from '../../ui/FormControls';
import type { LogScopeOption } from '../logsCenterHelpers';
import {
  COMPACT_ACCENT_DISABLED_BTN_CLS,
  COMPACT_BTN_CLS,
  LOG_LEVEL_OPTIONS,
  getRuntimeDebugButtonMeta,
} from './types';

interface LiveLogsFilterBarProps {
  level: string;
  scope?: string;
  availableScopes?: readonly LogScopeOption[];
  keyword: string;
  logLevelStatus: LogLevelStatus | null;
  logLevelBusy: boolean;
  onLevelChange: (level: string) => void;
  onScopeChange?: (scope: string) => void;
  onKeywordChange: (keyword: string) => void;
  onChangeRuntimeLogLevel?: (level: string) => void;
}

export function LiveLogsFilterBar({
  level,
  scope = 'ALL',
  availableScopes = [],
  keyword,
  logLevelStatus,
  logLevelBusy,
  onLevelChange,
  onScopeChange,
  onKeywordChange,
  onChangeRuntimeLogLevel,
}: LiveLogsFilterBarProps) {
  const debugMeta = getRuntimeDebugButtonMeta(logLevelStatus);
  const hasSelectedScope = scope === 'ALL' || availableScopes.some((item) => item.scope === scope);

  return (
    <div className="flex flex-wrap items-center gap-2 flex-1 min-w-0 w-full sm:w-auto">
      <FilterSelect
        label="按日志级别筛选"
        size="compact"
        value={level}
        onChange={(e) => onLevelChange(e.target.value)}
        className="lg:h-8 max-lg:min-h-[44px] rounded-lg px-2.5 w-28"
      >
        {LOG_LEVEL_OPTIONS.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </FilterSelect>
      {onScopeChange && (
        <FilterSelect
          label="按模块筛选"
          size="compact"
          value={scope}
          onChange={(e) => onScopeChange(e.target.value)}
          className="lg:h-8 max-lg:min-h-[44px] rounded-lg px-2.5 w-36"
        >
          <option value="ALL">全部模块</option>
          {!hasSelectedScope && <option value={scope}>{scope}</option>}
          {availableScopes.map((item) => (
            <option key={item.scope} value={item.scope}>
              {item.scope} ({item.count})
            </option>
          ))}
        </FilterSelect>
      )}
      {onChangeRuntimeLogLevel && (
        <button
          type="button"
          aria-pressed={debugMeta.isDebugActive}
          aria-busy={logLevelBusy || undefined}
          disabled={logLevelBusy || debugMeta.isLevelOverridden}
          title={debugMeta.title}
          onClick={() => onChangeRuntimeLogLevel(debugMeta.nextLevel)}
          className={debugMeta.isDebugActive ? COMPACT_ACCENT_DISABLED_BTN_CLS : COMPACT_BTN_CLS}
        >
          <Bug className="h-3.5 w-3.5" aria-hidden="true" />
          <span>{debugMeta.label}</span>
        </button>
      )}
      <SearchField
        value={keyword}
        onChange={onKeywordChange}
        label="筛选模块或关键字"
        placeholder="筛选模块或关键字..."
        className="w-full sm:flex-1 sm:min-w-[160px] sm:max-w-xs lg:[&_input]:h-8 [&_input]:max-lg:min-h-[44px] [&_input]:text-base [&_input]:lg:text-xs"
      />
    </div>
  );
}
