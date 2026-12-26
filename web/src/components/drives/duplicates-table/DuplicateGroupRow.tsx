import { ExternalLink } from 'lucide-react';
import type { DuplicateSiblingGroup } from '../../../types/drives';
import { tableTdCls } from '../../ui/styles';
import { formatBytes, formatEpoch } from '../driveHelpers';
import { getConflictBadge, getDriveNodeUrl, resolveGroupNodes } from './duplicatesTableHelpers';

export function DuplicateGroupRow({ group }: { group: DuplicateSiblingGroup }) {
  const badge = getConflictBadge(group.conflict_kind);
  const nodes = resolveGroupNodes(group);

  return (
    <tr className="hover:bg-surface-subtle/60">
      <td className={`${tableTdCls} font-mono text-xs`}>{group.parent_path}</td>
      <td className={`${tableTdCls} font-medium text-xs`}>{group.name}</td>
      <td className={`${tableTdCls} whitespace-nowrap`}>
        <span
          className={`inline-flex items-center rounded px-1.5 py-0.5 text-[11px] font-medium ${badge.cls}`}
        >
          {badge.label}
        </span>
      </td>
      <td className={`${tableTdCls} font-mono text-xs text-ink-warning font-semibold`}>
        {group.count}
      </td>
      <td className={`${tableTdCls} text-xs`}>
        <div className="flex flex-wrap gap-1.5">
          {nodes.map((nd) => (
            <a
              key={nd.id}
              href={getDriveNodeUrl(nd.id, group.is_dir)}
              target="_blank"
              rel="noreferrer"
              title={`在 Google Drive 打开 (${nd.id})`}
              className="inline-flex items-center gap-1 rounded border border-border-default bg-surface-subtle px-1.5 py-0.5 text-[11px] text-ink-secondary hover:border-border-strong hover:text-ink-primary"
            >
              <span className="font-semibold">
                {group.is_dir ? `${nd.child_count} 子项` : formatBytes(nd.size)}
              </span>
              <span className="text-ink-muted">{formatEpoch(nd.modified_time)}</span>
              <span className="font-mono text-ink-muted">{nd.id.slice(0, 8)}…</span>
              <ExternalLink className="h-2.5 w-2.5 text-ink-muted" aria-hidden="true" />
              <span className="sr-only">（在新窗口打开）</span>
            </a>
          ))}
        </div>
      </td>
    </tr>
  );
}
