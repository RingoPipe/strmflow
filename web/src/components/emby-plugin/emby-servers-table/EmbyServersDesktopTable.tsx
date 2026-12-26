import { MetaTag } from '../../ui/PrecisionPrimitives';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { Switch } from '../../ui/FormControls';
import { tableTdCls, tableThCls } from '../../ui/styles';
import { formatRefreshTriggers } from '../embyPluginHelpers';
import { EmbyServerRowActions } from './EmbyServerRowActions';
import type { EmbyServersTableProps } from './types';

export function EmbyServersDesktopTable({
  servers,
  testingServerId = null,
  onToggleEnabled,
  onTestServer,
  onEditServer,
  onDeleteServer,
}: EmbyServersTableProps) {
  return (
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
                <MetaTag className="ml-1.5">
                  {srv.server_type === 'jellyfin' ? 'Jellyfin' : 'Emby'}
                </MetaTag>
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
              <td className={`${tableTdCls} font-mono text-xs`}>{srv.path_mappings.length} 条</td>
              <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                <EmbyServerRowActions
                  server={srv}
                  index={idx}
                  testing={testingServerId === srv.id}
                  className="inline-flex items-center gap-1.5"
                  onTestServer={onTestServer}
                  onEditServer={onEditServer}
                  onDeleteServer={onDeleteServer}
                />
              </td>
            </tr>
          ))
        )}
      </tbody>
    </ScrollableTable>
  );
}
