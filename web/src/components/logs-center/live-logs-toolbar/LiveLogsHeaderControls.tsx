import { Copy, Download, Eraser, RefreshCw } from 'lucide-react';
import type { SseConnectionStatus } from '../../../stores/sseLogStore';
import { SseStatusBadge } from '../../SseStatusBadge';
import { COMPACT_BTN_CLS, COMPACT_DANGER_BTN_CLS } from './types';

interface LiveLogsSseMetaProps {
  sseStatus: Exclude<SseConnectionStatus, 'connected'>;
  onReconnect?: () => void;
}

export function LiveLogsSseMeta({ sseStatus, onReconnect }: LiveLogsSseMetaProps) {
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <SseStatusBadge status={sseStatus} variant="pill" />
      {onReconnect && (
        <button
          type="button"
          aria-busy={sseStatus === 'reconnecting' || undefined}
          onClick={onReconnect}
          className={COMPACT_BTN_CLS}
        >
          <RefreshCw
            className={`h-3.5 w-3.5${sseStatus === 'reconnecting' ? ' animate-spin motion-reduce:animate-none' : ''}`}
            aria-hidden="true"
          />
          <span>重新连接</span>
        </button>
      )}
    </div>
  );
}

interface LiveLogsDesktopActionsProps {
  count: number;
  onCopyVisible: () => void;
  onExportLogs: () => void;
  onClearBuffer: () => void;
}

export function LiveLogsDesktopActions({
  count,
  onCopyVisible,
  onExportLogs,
  onClearBuffer,
}: LiveLogsDesktopActionsProps) {
  return (
    <div className="hidden md:flex items-center gap-1.5">
      <button
        type="button"
        disabled={count === 0}
        onClick={onCopyVisible}
        className={COMPACT_BTN_CLS}
      >
        <Copy className="h-3.5 w-3.5" aria-hidden="true" />
        <span>复制</span>
      </button>
      <button
        type="button"
        disabled={count === 0}
        onClick={onExportLogs}
        className={COMPACT_BTN_CLS}
      >
        <Download className="h-3.5 w-3.5" aria-hidden="true" />
        <span>导出 .log</span>
      </button>
      <button type="button" onClick={onClearBuffer} className={COMPACT_DANGER_BTN_CLS}>
        <Eraser className="h-3.5 w-3.5" aria-hidden="true" />
        <span>清空缓冲</span>
      </button>
    </div>
  );
}
