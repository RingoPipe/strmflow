import { Cloud, HardDrive, Lock, Radio, X } from 'lucide-react';
import type { FmListResp, FmStorageMedium } from '../../../types';
import { FilterSelect } from '../../ui/FormControls';
import { MetaTag } from '../../ui/PrecisionPrimitives';
import { btnGhostCls, selectInlineCls } from '../../ui/styles';
import { formatMediumOptionLabel } from './toolbarHelpers';

interface ToolbarRootSelectorProps {
  paneLabel?: string;
  isActivePane: boolean;
  isGdrive: boolean;
  readOnly: boolean;
  activeMedium: FmStorageMedium | null;
  localMedia: FmStorageMedium[];
  mountMedia: FmStorageMedium[];
  gdriveMedia: FmStorageMedium[];
  listing: FmListResp | null;
  loading: boolean;
  liveMode: boolean;
  onSelectMedium: (mediumId: string) => void;
  onRemoveCustomRoot: () => void;
  onLiveRefresh: () => void;
  onLiveModeChange: (live: boolean) => void;
}

export function ToolbarRootSelector({
  paneLabel,
  isActivePane,
  isGdrive,
  readOnly,
  activeMedium,
  localMedia,
  mountMedia,
  gdriveMedia,
  listing,
  loading,
  liveMode,
  onSelectMedium,
  onRemoveCustomRoot,
  onLiveRefresh,
  onLiveModeChange,
}: ToolbarRootSelectorProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5 border-b border-border-subtle bg-surface-subtle/60">
      <div className="flex items-center gap-2 min-w-0 flex-1">
        {paneLabel && (
          <span
            className={`rounded-[5px] px-1.5 py-0.5 text-[11px] font-semibold shrink-0 ${
              isActivePane
                ? 'bg-surface-accent text-ink-accent'
                : 'border border-border-default bg-surface-card text-ink-muted'
            }`}
          >
            {paneLabel}
          </span>
        )}
        <div className="flex items-center gap-1.5 min-w-0 flex-1 max-w-md">
          {isGdrive ? (
            <Cloud className="h-4 w-4 text-ink-secondary shrink-0" aria-hidden="true" />
          ) : (
            <HardDrive className="h-4 w-4 text-ink-success shrink-0" aria-hidden="true" />
          )}
          <FilterSelect
            label="选择网盘或目录"
            value={activeMedium?.id || ''}
            onChange={(e) => onSelectMedium(e.target.value)}
            className={`${selectInlineCls} lg:h-8 text-xs flex-1 min-w-0`}
          >
            {localMedia.length > 0 && (
              <optgroup label="本地目录">
                {localMedia.map((m) => (
                  <option key={m.id} value={m.id}>
                    {formatMediumOptionLabel(m)}
                  </option>
                ))}
              </optgroup>
            )}
            {mountMedia.length > 0 && (
              <optgroup label="挂载目录">
                {mountMedia.map((m) => (
                  <option key={m.id} value={m.id}>
                    {formatMediumOptionLabel(m)}
                  </option>
                ))}
              </optgroup>
            )}
            {gdriveMedia.length > 0 && (
              <optgroup label="Google Drive 网盘">
                {gdriveMedia.map((m) => (
                  <option key={m.id} value={m.id}>
                    {formatMediumOptionLabel(m, true)}
                  </option>
                ))}
              </optgroup>
            )}
          </FilterSelect>
          {activeMedium?.removable && (
            <button
              type="button"
              title="移除该自定义快捷目录"
              aria-label="移除该自定义快捷目录"
              onClick={onRemoveCustomRoot}
              className="h-11 w-11 lg:h-8 lg:w-8 inline-flex items-center justify-center rounded-md border border-border-default bg-surface-card text-ink-muted hover:text-ink-danger hover:border-border-danger transition-colors shrink-0"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          )}
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-1.5 shrink-0">
        {readOnly && (
          <MetaTag className="border-border-warning bg-surface-warning text-ink-warning">
            <Lock className="h-3 w-3" aria-hidden="true" /> 只读
          </MetaTag>
        )}
        {isGdrive && listing && (
          <>
            <MetaTag className={listing.source === 'live_api' ? 'text-ink-success' : ''}>
              {listing.source === 'live_api' ? '实时 API' : '目录树'}
            </MetaTag>
            <button
              type="button"
              disabled={loading}
              onClick={onLiveRefresh}
              title="实时拉取当前目录并同步本地树"
              className={`${btnGhostCls} lg:h-7 text-[11px]`}
            >
              <Radio className="h-3 w-3 text-ink-success" aria-hidden="true" />
              实时刷新
            </button>
            <label
              className="inline-flex items-center gap-1.5 text-[11px] text-ink-muted cursor-pointer select-none pl-1"
              title="进入云端目录时实时查询 API"
            >
              <input
                type="checkbox"
                checked={liveMode}
                onChange={(e) => onLiveModeChange(e.target.checked)}
                className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400 h-3.5 w-3.5"
              />
              实时模式
            </label>
          </>
        )}
      </div>
    </div>
  );
}
