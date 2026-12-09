import { Cloud, HardDrive, Lock, Radio, X } from 'lucide-react';
import type { FmListResp, FmStorageMedium } from '../../../types';
import { FilterSelect, btnGhostCls, selectInlineCls } from '../../UiPrimitives';
import { formatMediumOptionLabel } from './toolbarHelpers';

export interface ToolbarRootSelectorProps {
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
    <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5 border-b border-slate-200/80 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/80">
      <div className="flex items-center gap-2 min-w-0 flex-1">
        {paneLabel && (
          <span
            className={`rounded px-1.5 py-0.5 text-[11px] font-semibold shrink-0 ${
              isActivePane
                ? 'bg-blue-600 text-white'
                : 'bg-slate-200/80 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300'
            }`}
          >
            {paneLabel}
          </span>
        )}
        <div className="flex items-center gap-1.5 min-w-0 flex-1 max-w-md">
          {isGdrive ? (
            <Cloud className="h-4 w-4 text-blue-500 shrink-0" />
          ) : (
            <HardDrive className="h-4 w-4 text-emerald-600 dark:text-emerald-400 shrink-0" />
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
              className="h-11 w-11 lg:h-8 lg:w-8 inline-flex items-center justify-center rounded-md border border-slate-200 dark:border-zinc-700 text-ink-muted hover:text-red-500 hover:border-red-200 dark:hover:border-red-800 transition-colors shrink-0"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-1.5 shrink-0">
        {readOnly && (
          <span className="inline-flex items-center gap-1 rounded-full bg-amber-50 dark:bg-amber-950/50 border border-amber-200/80 dark:border-amber-800/60 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300">
            <Lock className="h-3 w-3" /> 只读
          </span>
        )}
        {isGdrive && listing && (
          <>
            <span
              className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium border ${
                listing.source === 'live_api'
                  ? 'bg-blue-50 dark:bg-blue-950/50 border-blue-200 dark:border-blue-800/70 text-blue-700 dark:text-blue-300'
                  : 'bg-slate-100 dark:bg-zinc-800 border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300'
              }`}
            >
              {listing.source === 'live_api' ? '实时 API' : '目录树'}
            </span>
            <button
              type="button"
              disabled={loading}
              onClick={onLiveRefresh}
              title="调用 Google Drive API 实时拉取当前目录并同步本地目录树"
              className={`${btnGhostCls} lg:h-7 text-[11px]`}
            >
              <Radio className="h-3 w-3 text-blue-500" />
              实时刷新
            </button>
            <label
              className="inline-flex items-center gap-1 text-[11px] text-slate-600 dark:text-zinc-400 cursor-pointer select-none pl-1"
              title="开启后每次进入云端目录均实时查询 Google API"
            >
              <input
                type="checkbox"
                checked={liveMode}
                onChange={(e) => onLiveModeChange(e.target.checked)}
                className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
              />
              实时模式
            </label>
          </>
        )}
      </div>
    </div>
  );
}
