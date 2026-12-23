export interface FmStorageMedium {
  id: string;
  medium: 'local' | 'gdrive';
  group: 'local' | 'mount' | 'gdrive';
  label: string;
  subtitle: string;
  root_path: string;
  drive_id: string;
  read_only: boolean;
  removable: boolean;
  exists?: boolean;
  account_name?: string;
  account_email?: string;
  pool_name?: string;
  pool_size?: number;
  pool_projects?: number;
  read_stream_summary?: string;
  write_stream_summary?: string;
}

interface FmBreadcrumb {
  id: string;
  name: string;
  path: string;
}

export interface FmEntry {
  id: string;
  name: string;
  path: string;
  parent_id: string;
  is_dir: boolean;
  size: number;
  modified_time: number;
  ext: string;
  media_kind: 'dir' | 'video' | 'strm' | 'subtitle' | 'image' | 'text' | 'other' | string;
  strm_target?: string | null;
}

export interface FmListResp {
  medium: 'local' | 'gdrive' | string;
  drive_id: string;
  current_id: string;
  current_path: string;
  source: 'local' | 'tree' | 'live_api' | string;
  read_only: boolean;
  account_name?: string;
  account_email?: string;
  pool_name?: string;
  pool_size?: number;
  pool_projects?: number;
  read_stream_summary?: string;
  write_stream_summary?: string;
  breadcrumbs: FmBreadcrumb[];
  entries: FmEntry[];
}

export interface FmSearchResp {
  medium: 'local' | 'gdrive' | string;
  query: string;
  truncated: boolean;
  entries: FmEntry[];
}
