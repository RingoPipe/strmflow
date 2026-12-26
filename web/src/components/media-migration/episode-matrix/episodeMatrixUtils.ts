import type { SeasonCatalogDetail, VersionEpisodeCell } from '../../../types/mediaCatalog';

export function formatBytesShort(bytes: number): string {
  if (!bytes || bytes <= 0) return '';
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(0)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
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
  const epCount = Math.max(
    season.expected_episodes,
    ...season.versions.map((v) => v.cells.length),
    0
  );
  const epNumbers = Array.from({ length: epCount }, (_, idx) => idx + 1);
  const cellMinPx = epCount <= 16 ? 20 : epCount <= 26 ? 14 : 12;
  const denseGrid = epCount > 16;
  const stickyAction = epCount > 26;
  const rowGridCols = showQuickMigrate
    ? 'grid-cols-[minmax(120px,156px)_1fr_54px_88px]'
    : 'grid-cols-[minmax(130px,176px)_1fr_64px]';

  return {
    epCount,
    epNumbers,
    cellMinPx,
    denseGrid,
    stickyAction,
    rowGridCols,
  };
}
