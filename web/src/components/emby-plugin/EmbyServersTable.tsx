import { useIsMobile } from '../../hooks/useMediaQuery';
import { Panel } from '../ui/Layout';
import { EmbyServersDesktopTable } from './emby-servers-table/EmbyServersDesktopTable';
import { EmbyServersMobileList } from './emby-servers-table/EmbyServersMobileList';
import type { EmbyServersTableProps } from './emby-servers-table/types';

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
        <EmbyServersMobileList
          servers={servers}
          testingServerId={testingServerId}
          onToggleEnabled={onToggleEnabled}
          onTestServer={onTestServer}
          onEditServer={onEditServer}
          onDeleteServer={onDeleteServer}
        />
      ) : (
        <EmbyServersDesktopTable
          servers={servers}
          testingServerId={testingServerId}
          onToggleEnabled={onToggleEnabled}
          onTestServer={onTestServer}
          onEditServer={onEditServer}
          onDeleteServer={onDeleteServer}
        />
      )}
    </Panel>
  );
}
