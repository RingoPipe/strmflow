import React from 'react';
import {
  ChevronRight,
  CornerLeftUp,
  Lock,
  Radio,
  Wrench,
  Cloud,
  FolderPlus,
  GitCompare,
  HardDrive,
  Loader2,
  RefreshCw,
  X,
} from 'lucide-react';
import {
  FilterSelect,
  SearchField,
  btnGhostCls,
  selectInlineCls,
} from '../UiPrimitives';
import type { FilePaneController } from './hooks/useFilePaneState';

export function FilePaneToolbar({ ctrl }: { ctrl: FilePaneController }) {
  const {
    paneLabel,
    isActivePane,
    setSelectedMediumId,
    activeMedium,
    listing,
    loading,
    error,
    liveMode,
    setLiveMode,
    searchMode,
    setSearchMode,
    searchInput,
    setSearchInput,
    kindFilter,
    setKindFilter,
    globalResults,
    setGlobalResults,
    searchingGlobal,
    editingPath,
    setEditingPath,
    pathDraft,
    setPathDraft,
    setShowMkdir,
    setMkdirName,
    setShowCompareStrm,
    setShowLocalOrganize,
    busyAction,
    loadDirectory,
    refreshCurrent,
    handleGlobalSearch,
    readOnly,
    isGdrive,
    handleGoParent,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    localMedia,
    mountMedia,
    gdriveMedia,
    dropHighlight,
    setDropHighlight,
    handleDragOverTarget,
    handleDropOnTarget,
  } = ctrl;

  return (
    <>
      {/* Pane Header: Medium Switcher + Source Badge */}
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
              onChange={(e) => setSelectedMediumId(e.target.value)}
              className={`${selectInlineCls} lg:h-8 text-xs flex-1 min-w-0`}
            >
              {localMedia.length > 0 && (
                <optgroup label="本地目录">
                  {localMedia.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label} ({m.subtitle})
                    </option>
                  ))}
                </optgroup>
              )}
              {mountMedia.length > 0 && (
                <optgroup label="挂载目录">
                  {mountMedia.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label} ({m.subtitle})
                    </option>
                  ))}
                </optgroup>
              )}
              {gdriveMedia.length > 0 && (
                <optgroup label="Google Drive 网盘">
                  {gdriveMedia.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label} ({m.subtitle}){m.read_only ? ' [只读]' : ''}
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
                onClick={() => void handleRemoveCustomRoot()}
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
                onClick={() => void refreshCurrent(true)}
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
                  onChange={(e) => setLiveMode(e.target.checked)}
                  className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                />
                实时模式
              </label>
            </>
          )}
        </div>
      </div>

      {/* Cloud Drive Carrier & Stream Status Strip */}
      {isGdrive && activeMedium && (
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 px-3.5 py-1.5 border-b border-slate-100 dark:border-zinc-800/80 bg-indigo-50/40 dark:bg-indigo-950/20 text-[11px]">
          <span
            title={listing?.account_email || activeMedium.account_email || ''}
            className="inline-flex items-center gap-1 text-slate-700 dark:text-zinc-200 font-medium"
          >
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                readOnly ? 'bg-amber-500' : 'bg-emerald-500'
              }`}
            />
            主账号：{listing?.account_name || activeMedium.account_name || '未绑定'}
          </span>
          <span className="text-ink-subtle">|</span>
          <span className="inline-flex items-center gap-1 rounded bg-indigo-100/80 dark:bg-indigo-950/70 border border-indigo-200/80 dark:border-indigo-800/60 px-1.5 py-0.5 text-indigo-700 dark:text-indigo-300">
            {listing?.read_stream_summary || activeMedium.read_stream_summary || '读流：单账号'}
          </span>
          <span
            className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 ${
              readOnly
                ? 'bg-amber-50 dark:bg-amber-950/40 border-amber-200/80 dark:border-amber-800/60 text-amber-700 dark:text-amber-300'
                : 'bg-emerald-50 dark:bg-emerald-950/40 border-emerald-200/80 dark:border-emerald-800/60 text-emerald-700 dark:text-emerald-300'
            }`}
          >
            {listing?.write_stream_summary || activeMedium.write_stream_summary || (readOnly ? '只读锁定' : '可写')}
          </span>
        </div>
      )}

      {/* Breadcrumbs (also Drag-and-Drop targets!) + Local Direct Path Input */}
      <div className="flex items-center justify-between gap-2 px-3.5 py-2 border-b border-slate-100 dark:border-zinc-800/80 bg-white dark:bg-zinc-900">
        <div className="flex items-center gap-1.5 min-w-0 flex-1">
          <button
            type="button"
            disabled={!listing || listing.breadcrumbs.length <= 1 || loading}
            onClick={handleGoParent}
            title="返回上一级"
            aria-label="返回上一级"
            className="h-11 w-11 lg:h-7 lg:w-7 inline-flex items-center justify-center rounded border border-slate-200 dark:border-zinc-700/80 text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800 disabled:opacity-40 shrink-0"
          >
            <CornerLeftUp className="h-3.5 w-3.5" />
          </button>

          {editingPath && !isGdrive ? (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                setEditingPath(false);
                if (activeMedium && pathDraft.trim()) {
                  void loadDirectory(activeMedium, { path: pathDraft.trim() });
                }
              }}
              className="flex items-center gap-1.5 flex-1 min-w-0"
            >
              <input
                value={pathDraft}
                onChange={(e) => setPathDraft(e.target.value)}
                aria-label="输入目录路径"
                autoFocus
                onBlur={() => setEditingPath(false)}
                className="flex-1 h-11 lg:h-7 rounded border border-blue-400 bg-white dark:bg-zinc-950 px-2 text-xs font-mono text-slate-800 dark:text-zinc-100 focus-visible:outline-none focus-visible:border-blue-600 dark:focus-visible:border-blue-500 focus-visible:ring-2 focus-visible:ring-blue-500/40"
              />
            </form>
          ) : (
            <div className="flex items-center flex-wrap gap-0.5 text-xs min-w-0 overflow-hidden">
              {(listing?.breadcrumbs || []).map((b, idx, arr) => {
                const bcKey = `bc:${b.id}:${b.path}`;
                const isDropOver = dropHighlight?.targetKey === bcKey;
                return (
                  <React.Fragment key={`${b.id}-${idx}`}>
                    {idx > 0 && <ChevronRight className="h-3 w-3 text-ink-muted shrink-0" />}
                    <button
                      type="button"
                      onClick={() =>
                        activeMedium &&
                        void loadDirectory(activeMedium, { path: b.path, folderId: b.id })
                      }
                      onDragOver={(e) => handleDragOverTarget(e, bcKey, b.path, b.id)}
                      onDragLeave={() =>
                        setDropHighlight((cur) => (cur?.targetKey === bcKey ? null : cur))
                      }
                      onDrop={(e) => handleDropOnTarget(e, b.path, b.id)}
                      className={`inline-flex items-center justify-center rounded px-2 lg:px-1.5 py-2.5 lg:py-0.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 truncate max-w-[180px] transition-all ${
                        isDropOver
                          ? 'ring-2 ring-blue-500 bg-blue-50 dark:bg-blue-950/60 text-blue-700 dark:text-blue-300 font-semibold'
                          : idx === arr.length - 1
                            ? 'font-semibold text-slate-800 dark:text-zinc-100 bg-slate-100 dark:bg-zinc-800'
                            : 'text-ink-muted hover:text-blue-600 dark:hover:text-blue-400 hover:bg-slate-50 dark:hover:bg-zinc-800/60'
                      }`}
                      title={b.path}
                    >
                      {b.name}
                    </button>
                  </React.Fragment>
                );
              })}
            </div>
          )}
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {!isGdrive && (
            <button
              type="button"
              onClick={() => {
                setPathDraft(listing?.current_path || '');
                setEditingPath((v) => !v);
              }}
              title="手动输入路径跳转"
              className="h-11 lg:h-7 px-2.5 lg:px-2 rounded text-xs lg:text-[11px] text-ink-muted hover:text-blue-600 hover:bg-slate-50 dark:hover:bg-zinc-800"
            >
              跳转路径
            </button>
          )}
          <button
            type="button"
            disabled={loading}
            onClick={() => void refreshCurrent(false)}
            title="刷新当前列表"
            aria-label="刷新当前列表"
            className="h-11 w-11 lg:h-7 lg:w-7 inline-flex items-center justify-center rounded border border-slate-200 dark:border-zinc-700/80 text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin text-blue-500' : ''}`} />
          </button>
        </div>
      </div>

      {/* Search + Utility Action Row */}
      <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 border-b border-slate-100 dark:border-zinc-800/80 bg-slate-50/40 dark:bg-zinc-950/30">
        <form onSubmit={(e) => void handleGlobalSearch(e)} className="flex flex-wrap items-center gap-1.5 flex-1 min-w-0">
          <div className="inline-flex rounded-md border border-slate-200 dark:border-zinc-700 overflow-hidden shrink-0">
            <button
              type="button"
              onClick={() => {
                setSearchMode('local');
                setGlobalResults(null);
              }}
              className={`px-2.5 lg:px-2 h-11 lg:h-7 text-xs lg:text-[11px] font-medium transition-colors ${
                searchMode === 'local'
                  ? 'bg-blue-600 text-white'
                  : 'bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-400'
              }`}
            >
              当前筛选
            </button>
            <button
              type="button"
              onClick={() => setSearchMode('global')}
              className={`px-2.5 lg:px-2 h-11 lg:h-7 text-xs lg:text-[11px] font-medium transition-colors ${
                searchMode === 'global'
                  ? 'bg-blue-600 text-white'
                  : 'bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-400'
              }`}
            >
              全局搜索
            </button>
          </div>

          <SearchField
            value={searchInput}
            onChange={(next) => {
              setSearchInput(next);
              if (!next.trim()) setGlobalResults(null);
            }}
            onClear={() => {
              setSearchInput('');
              setGlobalResults(null);
            }}
            label={searchMode === 'global' ? '全局搜索文件' : '过滤当前目录'}
            placeholder={
              searchMode === 'global'
                ? isGdrive
                  ? '按回车秒搜全盘目录树...'
                  : '按回车递归搜索当前目录...'
                : '过滤当前目录...'
            }
            className="flex-1 min-w-[140px]"
            inputClassName="w-full h-11 lg:h-7 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 pl-7 pr-9 lg:pr-8 text-xs text-slate-800 dark:text-zinc-100 placeholder:text-ink-subtle focus:border-blue-500 focus:outline-none"
          />

          {searchMode === 'global' && (
            <button
              type="submit"
              disabled={searchingGlobal || !searchInput.trim()}
              className={`${btnGhostCls} lg:h-7`}
            >
              {searchingGlobal ? <Loader2 className="h-3 w-3 animate-spin" /> : '搜索'}
            </button>
          )}

          <FilterSelect
            label="按文件类型筛选"
            value={kindFilter}
            onChange={(e) => setKindFilter(e.target.value)}
            className="h-11 lg:h-7 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-700 dark:text-zinc-300"
          >
            <option value="all">全部类型</option>
            <option value="dir">文件夹</option>
            <option value="video">视频</option>
            <option value="strm">STRM</option>
            <option value="subtitle">字幕</option>
            <option value="image">图片</option>
            <option value="text">文本/NFO</option>
          </FilterSelect>
        </form>

        <div className="flex flex-wrap items-center gap-1.5 shrink-0">
          {!readOnly && (
            <button
              type="button"
              onClick={() => {
                setMkdirName('');
                setShowMkdir(true);
              }}
              className={btnGhostCls}
            >
              <FolderPlus className="h-3.5 w-3.5" />
              新建文件夹
            </button>
          )}
          {isGdrive ? (
            <>
              <button
                type="button"
                disabled={!listing}
                onClick={() => setShowCompareStrm(true)}
                className={btnGhostCls}
              >
                <GitCompare className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400" />
                对照 STRM
              </button>
              <button
                type="button"
                disabled={busyAction || !listing}
                onClick={() => void handleNotifyRefresh(true, false)}
                className={btnGhostCls}
              >
                <RefreshCw className="h-3 w-3" />
                刷 Rclone
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                disabled={!listing}
                onClick={() => setShowLocalOrganize(true)}
                className={btnGhostCls}
              >
                <Wrench className="h-3.5 w-3.5 text-amber-600 dark:text-amber-400" />
                目录整理
              </button>
              <button
                type="button"
                disabled={busyAction || !listing}
                onClick={() => void handleNotifyRefresh(false, true)}
                className={btnGhostCls}
              >
                <RefreshCw className="h-3 w-3" />
                刷 Emby
              </button>
            </>
          )}
        </div>
      </div>

      {/* Global Search Active Notice */}
      {globalResults && (
        <div className="flex items-center justify-between gap-2 px-3.5 py-1.5 border-b border-indigo-100 dark:border-indigo-900/50 bg-indigo-50/50 dark:bg-indigo-950/20 text-xs text-indigo-700 dark:text-indigo-300">
          <span>
            全局搜索「{globalResults.query}」找到 {globalResults.entries.length} 项
            {globalResults.truncated ? '（仅展示前 200 项）' : ''}
          </span>
          <button
            type="button"
            onClick={() => {
              setGlobalResults(null);
              setSearchInput('');
              setSearchMode('local');
            }}
            className="underline hover:no-underline"
          >
            返回目录浏览
          </button>
        </div>
      )}

      {/* Error Banner */}
      {error && (
        <div className="px-3.5 py-2.5 bg-red-50 dark:bg-red-950/40 border-b border-red-200 dark:border-red-900/60 text-xs text-red-600 dark:text-red-300">
          {error}
        </div>
      )}

    </>
  );
}
