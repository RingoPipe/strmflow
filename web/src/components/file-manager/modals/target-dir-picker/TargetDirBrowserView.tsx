import React from 'react';
import { ChevronRight, Folder } from 'lucide-react';
import type { FmEntry, FmListResp } from '../../../../types/filemanager';
import { AlertBanner } from '../../../ui/AlertBanner';
import { SkeletonListRows } from '../../../ui/Status';

export function TargetDirBrowserView({
  listing,
  dirs,
  loading,
  err,
  onNavigate,
}: {
  listing: FmListResp | null;
  dirs: FmEntry[];
  loading: boolean;
  err: string;
  onNavigate: (path: string, folderId: string) => void;
}) {
  return (
    <>
      {listing && (
        <div className="flex flex-wrap items-center gap-1 rounded-md bg-surface-subtle/70 border border-border-default px-2.5 py-1.5 text-xs">
          {listing.breadcrumbs.map((b, i) => (
            <React.Fragment key={`${b.id}-${i}`}>
              {i > 0 && <ChevronRight className="h-3 w-3 text-ink-muted" />}
              <button
                type="button"
                onClick={() => onNavigate(b.path, b.id)}
                className="hover:text-ink-success font-medium text-ink-secondary"
              >
                {b.name}
              </button>
            </React.Fragment>
          ))}
        </div>
      )}

      {err && (
        <AlertBanner variant="danger" compact>
          {err}
        </AlertBanner>
      )}

      <div className="rounded-lg border border-border-default max-h-64 overflow-y-auto divide-y divide-border-subtle">
        {loading ? (
          <SkeletonListRows rows={5} label="加载目录中..." />
        ) : dirs.length === 0 ? (
          <div className="py-10 text-center text-xs text-ink-muted">
            当前目录下没有子文件夹，可直接放到这里
          </div>
        ) : (
          dirs.map((d) => (
            <button
              key={d.id}
              type="button"
              onClick={() => onNavigate(d.path, d.id)}
              className="w-full flex items-center justify-between px-3.5 py-2.5 text-left text-xs hover:bg-surface-subtle/70 transition-colors"
            >
              <span className="flex items-center gap-2 min-w-0">
                <Folder className="h-4 w-4 text-amber-500 shrink-0" />
                <span className="truncate font-medium text-slate-800 dark:text-zinc-200">
                  {d.name}
                </span>
              </span>
              <ChevronRight className="h-3.5 w-3.5 text-ink-muted shrink-0" />
            </button>
          ))
        )}
      </div>
    </>
  );
}
