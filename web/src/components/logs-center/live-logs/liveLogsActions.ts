import { logsApi } from '../../../api/logs';
import { clearSseLogs, type DisplayLogEvent } from '../../../stores/sseLogStore';
import { notify } from '../../../stores/toastStore';
import { copyToClipboard } from '../../../utils/clipboard';
import { getErrorMessage } from '../../../utils/error';
import type { ConfirmFn } from '../../ui/confirmContext';
import { buildLogExportFilename, formatPlainLogLine } from '../logsCenterHelpers';

export interface CopyVisibleLogsOptions {
  isMounted?: () => boolean;
}

export async function copyVisibleLogs(
  filteredLogs: DisplayLogEvent[],
  options?: CopyVisibleLogsOptions
): Promise<void> {
  const isMounted = options?.isMounted ?? (() => true);
  if (filteredLogs.length === 0) {
    if (isMounted()) {
      notify('info', '当前无可复制的日志');
    }
    return;
  }
  const text = filteredLogs.map(formatPlainLogLine).join('\n');
  const ok = await copyToClipboard(text);
  if (!isMounted()) return;
  if (ok) {
    notify('success', `已复制 ${filteredLogs.length} 条日志`);
  } else {
    notify('error', '复制日志失败');
  }
}

export function exportVisibleLogs(filteredLogs: DisplayLogEvent[]): void {
  if (filteredLogs.length === 0) {
    notify('info', '当前无可导出的日志');
    return;
  }
  let url: string | null = null;
  let link: HTMLAnchorElement | null = null;
  try {
    const content = filteredLogs.map(formatPlainLogLine).join('\n');
    const blob = new Blob([content], { type: 'text/plain;charset=utf-8' });
    url = URL.createObjectURL(blob);
    link = document.createElement('a');
    link.href = url;
    link.download = buildLogExportFilename();
    document.body.appendChild(link);
    link.click();
    notify('success', `已导出 ${filteredLogs.length} 条日志`);
  } catch (e: unknown) {
    notify('error', getErrorMessage(e, '导出日志失败'));
  } finally {
    if (link && link.parentNode) {
      link.parentNode.removeChild(link);
    }
    if (url) {
      URL.revokeObjectURL(url);
    }
  }
}

export interface ClearLiveLogsOptions {
  isMounted?: () => boolean;
}

export async function clearLiveLogsBuffer(
  confirm: ConfirmFn,
  onBufferCleared: () => void,
  options?: ClearLiveLogsOptions
): Promise<void> {
  const isMounted = options?.isMounted ?? (() => true);
  const ok = await confirm({
    title: '清空运行日志缓冲',
    message: '确认清空当前内存中的实时运行日志缓冲吗？此操作不会删除磁盘日志文件。',
    confirmLabel: '确认清空',
    cancelLabel: '取消',
    danger: true,
  });
  if (!ok || !isMounted()) return;
  try {
    await logsApi.clearMemLogs();
    clearSseLogs();
    if (!isMounted()) return;
    onBufferCleared();
    notify('success', '已清空运行日志缓冲');
  } catch (e: unknown) {
    if (!isMounted()) return;
    notify('error', getErrorMessage(e, '清空运行日志失败'));
  }
}
