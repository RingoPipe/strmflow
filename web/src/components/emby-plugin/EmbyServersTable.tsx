import { Trash2 } from 'lucide-react';
import type { EmbyServerConfig } from '../../types';
import {
  Panel,
  ScrollableTable,
  Switch,
  btnDangerCls,
  btnGhostCls,
  tableTdCls,
  tableThCls,
} from '../UiPrimitives';
import { formatRefreshTriggers } from './embyPluginHelpers';

interface EmbyServersTableProps {
  servers: EmbyServerConfig[];
  onToggleEnabled: (idx: number, srv: EmbyServerConfig, enabled: boolean) => Promise<void>;
  onTestServer: (srv: EmbyServerConfig) => Promise<void>;
  onEditServer: (idx: number, srv: EmbyServerConfig) => void;
  onDeleteServer: (idx: number, srv: EmbyServerConfig) => Promise<void>;
}

export function EmbyServersTable({
  servers,
  onToggleEnabled,
  onTestServer,
  onEditServer,
  onDeleteServer,
}: EmbyServersTableProps) {
  return (
    <Panel noPad>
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
        <tbody>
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
                  {idx === 0 && (
                    <span className="ml-1.5 rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-ink-muted">
                      主服
                    </span>
                  )}
                </td>
                <td className={`${tableTdCls} font-mono text-xs`}>{srv.host}</td>
                <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>
                  {srv.public_host || '-'}
                </td>
                <td className={`${tableTdCls} font-mono text-xs`}>{srv.time_delay}s</td>
                <td className={`${tableTdCls} text-xs text-slate-600 dark:text-zinc-400`}>
                  {formatRefreshTriggers(srv)}
                </td>
                <td className={`${tableTdCls} font-mono text-xs`}>{srv.path_mappings.length} 条</td>
                <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                  <div className="inline-flex items-center gap-1.5">
                    <button type="button" onClick={() => onTestServer(srv)} className={btnGhostCls}>
                      测试连接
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
    </Panel>
  );
}
