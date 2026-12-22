import { Trash2 } from 'lucide-react';
import type { EmbyServerConfig } from '../../types/config';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { MetaTag } from '../ui/PrecisionPrimitives';
import { Panel } from '../ui/Layout';
import { ScrollableTable } from '../ui/ScrollableTable';
import { Switch } from '../ui/FormControls';
import { btnDangerCls, btnGhostCls, tableTdCls, tableThCls } from '../ui/styles';
import { formatRefreshTriggers } from './embyPluginHelpers';

interface EmbyServersTableProps {
  servers: EmbyServerConfig[];
  testingServerId?: string | null;
  onToggleEnabled: (idx: number, srv: EmbyServerConfig, enabled: boolean) => Promise<void>;
  onTestServer: (srv: EmbyServerConfig) => Promise<void>;
  onEditServer: (idx: number, srv: EmbyServerConfig) => void;
  onDeleteServer: (idx: number, srv: EmbyServerConfig) => Promise<void>;
}

export function EmbyServersTable({
  servers,
  testingServerId = null,
  onToggleEnabled,
  onTestServer,
  onEditServer,
  onDeleteServer,
}: EmbyServersTableProps) {
  const isMobile = useIsMobile();

  return (
    <Panel noPad title="Emby / Jellyfin 服务器" count={servers.length}>
      {isMobile ? (
        servers.length === 0 ? (
          <div className="py-10 text-center text-xs text-ink-muted">
            暂未添加 Emby / Jellyfin 服务器
          </div>
        ) : (
          <div className="divide-y divide-border-subtle">
            {servers.map((srv, idx) => (
              <div key={srv.id} className="p-3.5 space-y-2.5">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="font-medium text-sm text-ink-primary break-words">
                        {srv.name}
                      </span>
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
                <div className="flex flex-wrap items-center justify-end gap-1.5 pt-2 border-t border-border-subtle">
                  <button
                    type="button"
                    disabled={testingServerId === srv.id}
                    onClick={() => onTestServer(srv)}
                    className={btnGhostCls}
                  >
                    {testingServerId === srv.id ? '测试中...' : '测试连接'}
                  </button>
                  <button
                    type="button"
                    onClick={() => onEditServer(idx, srv)}
                    className={btnGhostCls}
                  >
                    编辑
                  </button>
                  <button
                    type="button"
                    aria-label={`删除服务器 ${srv.name}`}
                    onClick={() => onDeleteServer(idx, srv)}
                    className={btnDangerCls}
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )
      ) : (
        <ScrollableTable label="Emby 与 Jellyfin 服务器列表">
          <thead>
            <tr>
              <th scope="col" className={tableThCls}>
                启用
              </th>
              <th scope="col" className={tableThCls}>
                名称
              </th>
              <th scope="col" className={tableThCls}>
                内网地址
              </th>
              <th scope="col" className={tableThCls}>
                公网地址
              </th>
              <th scope="col" className={tableThCls}>
                延迟
              </th>
              <th scope="col" className={tableThCls}>
                触发范围
              </th>
              <th scope="col" className={tableThCls}>
                路径映射
              </th>
              <th scope="col" className={`${tableThCls} text-right`}>
                操作
              </th>
            </tr>
          </thead>
          <tbody className="sf-tbody">
            {servers.length === 0 ? (
              <tr>
                <td colSpan={8} className="py-10 text-center text-xs text-ink-muted">
                  暂未添加 Emby / Jellyfin 服务器
                </td>
              </tr>
            ) : (
              servers.map((srv, idx) => (
                <tr key={srv.id}>
                  <td className={tableTdCls}>
                    <Switch
                      checked={srv.enabled}
                      ariaLabel={`启用服务器 ${srv.name}`}
                      onChange={(v) => onToggleEnabled(idx, srv, v)}
                    />
                  </td>
                  <td className={`${tableTdCls} font-medium`}>
                    {srv.name}
                    {idx === 0 && <MetaTag className="ml-1.5">主服</MetaTag>}
                  </td>
                  <td className={`${tableTdCls} font-mono text-xs`}>{srv.host}</td>
                  <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>
                    {srv.public_host || '-'}
                  </td>
                  <td className={`${tableTdCls} font-mono text-xs`}>{srv.time_delay}s</td>
                  <td className={`${tableTdCls} text-xs text-ink-muted`}>
                    {formatRefreshTriggers(srv)}
                  </td>
                  <td className={`${tableTdCls} font-mono text-xs`}>
                    {srv.path_mappings.length} 条
                  </td>
                  <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                    <div className="inline-flex items-center gap-1.5">
                      <button
                        type="button"
                        disabled={testingServerId === srv.id}
                        onClick={() => onTestServer(srv)}
                        className={btnGhostCls}
                      >
                        {testingServerId === srv.id ? '测试中...' : '测试连接'}
                      </button>
                      <button
                        type="button"
                        onClick={() => onEditServer(idx, srv)}
                        className={btnGhostCls}
                      >
                        编辑
                      </button>
                      <button
                        type="button"
                        aria-label={`删除服务器 ${srv.name}`}
                        onClick={() => onDeleteServer(idx, srv)}
                        className={btnDangerCls}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </ScrollableTable>
      )}
    </Panel>
  );
}
