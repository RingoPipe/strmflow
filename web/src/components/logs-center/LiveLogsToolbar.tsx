import { PageHeader } from '../ui/PageHeader';
import { LiveLogsFilterBar } from './live-logs-toolbar/LiveLogsFilterBar';
import {
  LiveLogsDesktopActions,
  LiveLogsSseMeta,
} from './live-logs-toolbar/LiveLogsHeaderControls';
import { LiveLogsStreamControls } from './live-logs-toolbar/LiveLogsStreamControls';
import type { LiveLogsToolbarActions, LiveLogsToolbarState } from './live-logs-toolbar/types';

export type { LiveLogsToolbarActions, LiveLogsToolbarState } from './live-logs-toolbar/types';

interface LiveLogsToolbarProps {
  state: LiveLogsToolbarState;
  actions: LiveLogsToolbarActions;
}

export function LiveLogsToolbar({ state, actions }: LiveLogsToolbarProps) {
  const {
    count,
    level,
    scope = 'ALL',
    availableScopes = [],
    keyword,
    newestFirst,
    autoScrollLock,
    paused,
    pausedDelta,
    sseStatus = 'connected',
    logLevelStatus = null,
    logLevelBusy = false,
  } = state;
  const {
    onChangeRuntimeLogLevel,
    onReconnect,
    onLevelChange,
    onScopeChange,
    onKeywordChange,
    onToggleSortOrder,
    onToggleAutoScrollLock,
    onTogglePause,
    onCopyVisible,
    onExportLogs,
    onClearBuffer,
  } = actions;

  return (
    <div className="flex flex-col gap-3 shrink-0">
      <PageHeader
        title="运行日志"
        count={`${count} 条`}
        description="实时流式订阅后端同步引擎、Webhook 推送与外部服务联动日志"
        meta={
          sseStatus !== 'connected' ? (
            <LiveLogsSseMeta sseStatus={sseStatus} onReconnect={onReconnect} />
          ) : undefined
        }
        actions={
          <LiveLogsDesktopActions
            count={count}
            onCopyVisible={onCopyVisible}
            onExportLogs={onExportLogs}
            onClearBuffer={onClearBuffer}
          />
        }
      />

      <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center justify-between gap-2">
        <LiveLogsFilterBar
          level={level}
          scope={scope}
          availableScopes={availableScopes}
          keyword={keyword}
          logLevelStatus={logLevelStatus}
          logLevelBusy={logLevelBusy}
          onLevelChange={onLevelChange}
          onScopeChange={onScopeChange}
          onKeywordChange={onKeywordChange}
          onChangeRuntimeLogLevel={onChangeRuntimeLogLevel}
        />

        <LiveLogsStreamControls
          count={count}
          newestFirst={newestFirst}
          autoScrollLock={autoScrollLock}
          paused={paused}
          pausedDelta={pausedDelta}
          onToggleSortOrder={onToggleSortOrder}
          onToggleAutoScrollLock={onToggleAutoScrollLock}
          onTogglePause={onTogglePause}
          onCopyVisible={onCopyVisible}
          onExportLogs={onExportLogs}
          onClearBuffer={onClearBuffer}
        />
      </div>
    </div>
  );
}
