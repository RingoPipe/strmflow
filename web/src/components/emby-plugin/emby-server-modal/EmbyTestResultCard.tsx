import type { EmbyTestResult } from '../../../types/config';

interface EmbyTestResultCardProps {
  serverId: string;
  isEditing: boolean;
  testInfo: EmbyTestResult;
  onSelectLibraryLocation: (serverId: string, location: string) => void;
}

export function EmbyTestResultCard({
  serverId,
  isEditing,
  testInfo,
  onSelectLibraryLocation,
}: EmbyTestResultCardProps) {
  const libraries = Array.isArray(testInfo.libraries) ? testInfo.libraries : [];
  return (
    <div
      role="status"
      aria-live="polite"
      className="mt-3 rounded border border-border-success bg-surface-success/70 p-3 text-xs space-y-1.5"
    >
      <div className="font-medium text-emerald-800 dark:text-emerald-300">
        {testInfo.server_name} · v{testInfo.version} ({testInfo.operating_system})
      </div>
      {!isEditing && (
        <div className="text-[11px] text-ink-muted">
          请先保存服务器后再点击媒体库路径跳转强制刷新
        </div>
      )}
      <div className="flex flex-wrap gap-1.5">
        {libraries.flatMap((lib) =>
          (Array.isArray(lib.locations) ? lib.locations : []).map((loc, idx) => (
            <button
              key={`${lib.item_id}-${idx}`}
              type="button"
              disabled={!isEditing}
              onClick={() => {
                if (isEditing) {
                  onSelectLibraryLocation(serverId, loc);
                }
              }}
              className="rounded border border-border-default bg-surface-card px-2 py-0.5 font-mono text-[11px] hover:border-border-strong disabled:cursor-not-allowed disabled:opacity-60 disabled:hover:border-border-default"
            >
              {lib.name}: {loc}
            </button>
          ))
        )}
      </div>
    </div>
  );
}
