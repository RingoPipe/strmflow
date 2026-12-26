import type { EmbyServerConfig } from '../../../types/config';

export interface EmbyServersTableProps {
  servers: EmbyServerConfig[];
  testingServerId?: string | null;
  onToggleEnabled: (idx: number, srv: EmbyServerConfig, enabled: boolean) => Promise<void>;
  onTestServer: (srv: EmbyServerConfig) => Promise<void>;
  onEditServer: (idx: number, srv: EmbyServerConfig) => void;
  onDeleteServer: (idx: number, srv: EmbyServerConfig) => Promise<void>;
}

export interface EmbyServerRowActionsProps {
  server: EmbyServerConfig;
  index: number;
  testing: boolean;
  className: string;
  onTestServer: (srv: EmbyServerConfig) => Promise<void>;
  onEditServer: (idx: number, srv: EmbyServerConfig) => void;
  onDeleteServer: (idx: number, srv: EmbyServerConfig) => Promise<void>;
}
