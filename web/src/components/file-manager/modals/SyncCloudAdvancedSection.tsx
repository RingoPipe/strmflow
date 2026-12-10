import { useId } from 'react';
import { ArrowDown, ArrowUp, ChevronDown, ChevronRight, SlidersHorizontal } from 'lucide-react';
import type { CloudLinkType, StrmMode } from '../../../types';
import { DisclosureButton, inputCls, selectCls } from '../../UiPrimitives';
import type { SyncCloudFormFields, SyncCloudState } from './useSyncCloudModal';

export function SyncCloudAdvancedSection({
  state,
  setField,
  toggleAdvanced,
}: {
  state: SyncCloudState;
  setField: <K extends keyof SyncCloudFormFields>(field: K, value: SyncCloudFormFields[K]) => void;
  toggleAdvanced: () => void;
}) {
  const advancedPanelId = useId();

  return (
    <>
      <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 overflow-hidden">
        <DisclosureButton
          expanded={state.showAdvanced}
          controlsId={advancedPanelId}
          onClick={toggleAdvanced}
          className="w-full flex items-center justify-between px-3.5 py-2.5 bg-slate-50/70 dark:bg-zinc-900/70 text-xs font-medium text-slate-700 dark:text-zinc-300 hover:bg-slate-100/70 dark:hover:bg-zinc-800/70 transition-colors"
        >
          <span className="inline-flex items-center gap-1.5">
            <SlidersHorizontal className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
            高级 STRM 与过滤参数（模式、链接格式、扩展名、最小体积、排除词）
          </span>
          {state.showAdvanced ? (
            <ChevronDown className="h-4 w-4" aria-hidden="true" />
          ) : (
            <ChevronRight className="h-4 w-4" aria-hidden="true" />
          )}
        </DisclosureButton>

        {state.showAdvanced && (
          <div
            id={advancedPanelId}
            className="p-3.5 grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3 border-t border-slate-200/80 dark:border-zinc-800"
          >
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                STRM 模式
              </label>
              <select
                value={state.strmMode}
                onChange={(e) => setField('strmMode', e.target.value as StrmMode)}
                className={selectCls}
              >
                <option value="local">本地挂载路径 (local)</option>
                <option value="cloud">云端直链 URL (cloud)</option>
              </select>
            </div>
            {state.strmMode === 'cloud' && (
              <>
                <div>
                  <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                    直链格式
                  </label>
                  <select
                    value={state.cloudLinkType}
                    onChange={(e) => setField('cloudLinkType', e.target.value as CloudLinkType)}
                    className={selectCls}
                  >
                    <option value="cd2">CloudDrive2</option>
                    <option value="alist">AList</option>
                    <option value="fastemby_redia">FastEmby / Redia</option>
                    <option value="custom">自定义</option>
                  </select>
                </div>
                <div>
                  <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                    直链基础 URL
                  </label>
                  <input
                    value={state.cloudBaseUrl}
                    onChange={(e) => setField('cloudBaseUrl', e.target.value)}
                    placeholder="http://127.0.0.1:19798/static/..."
                    className={`${inputCls} font-mono text-xs`}
                  />
                </div>
                <div>
                  <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                    URL 后缀参数
                  </label>
                  <input
                    value={state.cloudUrlSuffix}
                    onChange={(e) => setField('cloudUrlSuffix', e.target.value)}
                    className={`${inputCls} font-mono text-xs`}
                  />
                </div>
              </>
            )}
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                最小视频体积 (MB)
              </label>
              <input
                type="number"
                min={0}
                value={state.minVideoSizeMb}
                onChange={(e) => setField('minVideoSizeMb', Number(e.target.value))}
                className={inputCls}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                路径剥离前缀
              </label>
              <input
                value={state.strmStripPrefix}
                onChange={(e) => setField('strmStripPrefix', e.target.value)}
                placeholder="选填"
                className={`${inputCls} font-mono text-xs`}
              />
            </div>
            <div className="sm:col-span-2">
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                视频扩展名
              </label>
              <input
                value={state.strmExts}
                onChange={(e) => setField('strmExts', e.target.value)}
                className={`${inputCls} font-mono text-xs`}
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                排除关键词（逗号分隔）
              </label>
              <input
                value={state.excludeKeywords}
                onChange={(e) => setField('excludeKeywords', e.target.value)}
                placeholder="sample,trailer"
                className={inputCls}
              />
            </div>
            <div className="sm:col-span-2 lg:col-span-3 flex flex-wrap items-center gap-5 pt-1">
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={state.forceOverwriteStrm}
                  onChange={(e) => setField('forceOverwriteStrm', e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                强制覆盖已存在的同名 STRM
              </label>
              <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={state.skipBdmv}
                  onChange={(e) => setField('skipBdmv', e.target.checked)}
                  className="rounded border-slate-300 text-blue-600"
                />
                跳过 BDMV / DVD 碎片文件
              </label>
            </div>
          </div>
        )}
      </div>

      {state.result && (
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 overflow-hidden">
          <div
            role="status"
            aria-live="polite"
            className={`flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 text-xs font-medium border-b border-slate-200 dark:border-zinc-800 ${
              state.result.dry_run
                ? 'bg-blue-50/70 dark:bg-blue-950/30 text-blue-700 dark:text-blue-300'
                : 'bg-emerald-50/70 dark:bg-emerald-950/30 text-emerald-700 dark:text-emerald-300'
            }`}
          >
            <span>
              {state.result.dry_run ? '预演结果（未写入磁盘）' : '同步执行完成'} · 目标：
              {state.result.output_dir}
            </span>
            <span className="inline-flex items-center gap-1 font-mono">
              <span>
                STRM +{state.result.strm_created}/~{state.result.strm_updated} · 元数据
              </span>
              <span className="inline-flex items-center gap-0.5">
                <ArrowDown className="h-3 w-3 shrink-0" aria-hidden="true" />
                {state.result.meta_downloaded}
              </span>
              <span>/</span>
              <span className="inline-flex items-center gap-0.5">
                <ArrowUp className="h-3 w-3 shrink-0" aria-hidden="true" />
                {state.result.meta_uploaded}
              </span>
              <span>
                · 跳过 {state.result.skipped}
                {state.result.failed > 0 ? ` · 失败 ${state.result.failed}` : ''}
              </span>
            </span>
          </div>
          {(state.result.messages.length > 0 || state.result.errors.length > 0) && (
            <div className="max-h-40 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/70 text-[11px] font-mono">
              {state.result.errors.map((err, i) => (
                <div
                  key={`e-${i}`}
                  role="alert"
                  className="px-3.5 py-1.5 text-red-600 dark:text-red-400 bg-red-50/40 dark:bg-red-950/20"
                >
                  [失败] {err}
                </div>
              ))}
              {state.result.messages.map((m, i) => {
                const [line1, line2] = m.split('\n');
                return (
                  <div key={`m-${i}`} className="px-3.5 py-1.5 space-y-0.5">
                    <div className="text-slate-700 dark:text-zinc-200 break-all">{line1}</div>
                    {line2 && (
                      <div className="text-emerald-600/90 dark:text-emerald-400/85 pl-3 break-all">
                        {line2}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </>
  );
}
