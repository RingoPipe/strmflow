import type { SeasonCatalogDetail, VersionEpisodeCell } from '../../../types/mediaCatalog';

export const MAX_RENDERED_EPISODES = 500;
export const MAX_RELEASE_GROUP_BYTES = 128;

const UTF8_ENCODER = new TextEncoder();

function hasControlChar(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) return true;
  }
  return false;
}

export function formatBytesShort(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '';
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(0)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

export function formatCellStateLabel(state: VersionEpisodeCell['state']): string {
  if (state === 'present') return '已入库';
  if (state === 'aired_missing') return '已播缺集';
  return '未播出';
}

export function validateReleaseGroupName(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return '请输入目标制作组名称';
  if (UTF8_ENCODER.encode(trimmed).length > MAX_RELEASE_GROUP_BYTES) {
    return '制作组名称长度不能超过 128 字节';
  }
  if (hasControlChar(trimmed)) {
    return '制作组名称不能包含控制字符';
  }
  if (trimmed === '.' || /[/\\]/.test(trimmed) || trimmed.includes('..')) {
    return '制作组名称不能包含路径分隔符、. 或 ..';
  }
  return null;
}

export function buildCellTooltip(cell: VersionEpisodeCell): string {
  const parts = [`第 ${cell.episode} 集`];
  if (cell.ep_title) parts.push(cell.ep_title);
  if (cell.air_date) parts.push(`播出: ${cell.air_date}`);
  if (cell.state === 'present') {
    const size = formatBytesShort(cell.file_size);
    parts.push(`已入库${cell.file_name ? ` · ${cell.file_name}` : ''}${size ? ` (${size})` : ''}`);
  } else if (cell.state === 'aired_missing') {
    parts.push('官方已播出 · 本版本未入库');
  } else {
    parts.push('官方尚未播出');
  }
  return parts.join('\n');
}

export interface MatrixLayoutMetrics {
  epCount: number;
  rawEpCount: number;
  truncatedCount: number;
  epNumbers: number[];
  cellMinPx: number;
  denseGrid: boolean;
  stickyAction: boolean;
  rowGridCols: string;
}

export function computeMatrixLayout(
  season: SeasonCatalogDetail,
  showQuickMigrate: boolean
): MatrixLayoutMetrics {
  const safeExpected =
    Number.isFinite(season?.expected_episodes) && season.expected_episodes > 0
      ? Math.trunc(season.expected_episodes)
      : 0;
  let maxCells = 0;
  for (const version of season.versions) {
    if (version.cells.length > maxCells) maxCells = version.cells.length;
  }
  const rawEpCount = Math.max(safeExpected, maxCells, 0);
  const epCount = Math.min(rawEpCount, MAX_RENDERED_EPISODES);
  const truncatedCount = Math.max(0, rawEpCount - epCount);
  const epNumbers = Array.from({ length: epCount }, (_, idx) => idx + 1);
  const cellMinPx = epCount <= 16 ? 20 : epCount <= 26 ? 14 : 12;
  const denseGrid = epCount > 16;
  const stickyAction = epCount > 26;
  const rowGridCols = showQuickMigrate
    ? 'grid-cols-[minmax(120px,156px)_1fr_54px_88px]'
    : 'grid-cols-[minmax(130px,176px)_1fr_64px]';

  return {
    epCount,
    rawEpCount,
    truncatedCount,
    epNumbers,
    cellMinPx,
    denseGrid,
    stickyAction,
    rowGridCols,
  };
}
