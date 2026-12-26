import { MetaTag } from '../../ui/PrecisionPrimitives';
import { Switch } from '../../ui/FormControls';
import { formatRefreshTriggers } from '../embyPluginHelpers';
import { EmbyServerRowActions } from './EmbyServerRowActions';
import type { EmbyServersTableProps } from './types';

export function EmbyServersMobileList({
  servers,
  testingServerId = null,
  onToggleEnabled,
  onTestServer,
  onEditServer,
  onDeleteServer,
}: EmbyServersTableProps) {
  if (servers.length === 0) {
    return (
      <div className="py-10 text-center text-xs text-ink-muted">
        暂未添加 Emby / Jellyfin 服务器
      </div>
    );
  }

  return (
    <div className="divide-y divide-border-subtle">
      {servers.map((srv, idx) => (
        <div key={srv.id} className="p-3.5 space-y-2.5">
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="font-medium text-sm text-ink-primary break-words">{srv.name}</span>
                <MetaTag>{srv.server_type === 'jellyfin' ? 'Jellyfin' : 'Emby'}</MetaTag>
                {idx === 0 && <MetaTag>主服</MetaTag>}
              </div>
              <div className="mt-0.5 font-mono text-xs text-ink-secondary break-all">
                {srv.host}
              </div>
              {srv.public_host && (
                <div className="mt-0.5 font-mono text-[11px] text-ink-muted break-all">
                  公网：{srv.public_host}
                </div>
              )}
              <div className="mt-1 flex flex-wrap items-center gap-2 text-[11.5px] text-ink-muted">
                <span className="font-mono">延迟 {srv.time_delay}s</span>
                <span>·</span>
                <span>{formatRefreshTriggers(srv)}</span>
                <span>·</span>
                <span className="font-mono">{srv.path_mappings.length} 条映射</span>
              </div>
            </div>
            <Switch
              checked={srv.enabled}
              ariaLabel={`启用服务器 ${srv.name}`}
              onChange={(v) => onToggleEnabled(idx, srv, v)}
            />
          </div>
          <EmbyServerRowActions
            server={srv}
            index={idx}
            testing={testingServerId === srv.id}
            className="flex flex-wrap items-center justify-end gap-1.5 pt-2 border-t border-border-subtle"
            onTestServer={onTestServer}
            onEditServer={onEditServer}
            onDeleteServer={onDeleteServer}
          />
        </div>
      ))}
    </div>
  );
}
