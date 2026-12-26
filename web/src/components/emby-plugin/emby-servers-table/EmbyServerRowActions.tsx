import { Trash2 } from 'lucide-react';
import { btnDangerCls, btnGhostCls } from '../../ui/styles';
import type { EmbyServerRowActionsProps } from './types';

export function EmbyServerRowActions({
  server,
  index,
  testing,
  className,
  onTestServer,
  onEditServer,
  onDeleteServer,
}: EmbyServerRowActionsProps) {
  return (
    <div className={className}>
      <button
        type="button"
        disabled={testing}
        aria-busy={testing || undefined}
        onClick={() => onTestServer(server)}
        className={btnGhostCls}
      >
        {testing ? '测试中...' : '测试连接'}
      </button>
      <button type="button" onClick={() => onEditServer(index, server)} className={btnGhostCls}>
        编辑
      </button>
      <button
        type="button"
        aria-label={`删除服务器 ${server.name}`}
        onClick={() => onDeleteServer(index, server)}
        className={btnDangerCls}
      >
        <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </div>
  );
}
