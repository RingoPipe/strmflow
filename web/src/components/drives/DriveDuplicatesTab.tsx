import { Layers, RefreshCw } from 'lucide-react';
import {
  Toolbar,
  btnPrimaryCls,
  btnSecondaryCls,
  selectInlineCls,
} from '../UiPrimitives';
import { DuplicatesTable } from './DuplicatesTable';
import type { DriveTreeController } from './useDriveTree';

type DupFilter = DriveTreeController['dupFilter'];

const DUP_FILTERS: readonly DupFilter[] = [
  'all',
  'dir_duplicate',
  'file_size_mismatch',
  'file_has_zero_byte',
  'file_identical',
];

function isDupFilter(value: string): value is DupFilter {
  return (DUP_FILTERS as readonly string[]).includes(value);
}

export function DriveDuplicatesTab({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    drives,
    dupDriveId,
    dupSummary,
    dupFilter,
    setDupFilter,
    loadingDup,
    setShowDedupeModal,
    setDedupeReport,
    loadDuplicates,
    duplicates,
    filteredDuplicates,
  } = ctrl;

  return (
        <div className="space-y-3">
          <Toolbar
            left={
              <div className="flex flex-wrap items-center gap-2">
                <select
                  value={dupDriveId}
                  onChange={(e) => {
                    setDedupeReport(null);
                    loadDuplicates(e.target.value);
                  }}
                  className={`${selectInlineCls} w-52`}
                >
                  {drives.map((d) => (
                    <option key={d.drive_id} value={d.drive_id}>
                      {d.drive_name}
                    </option>
                  ))}
                </select>
                <select
                  value={dupFilter}
                  onChange={(e) => {
                    if (isDupFilter(e.target.value)) {
                      setDupFilter(e.target.value);
                    }
                  }}
                  className={`${selectInlineCls} w-44`}
                >
                  <option value="all">全部重名项 ({duplicates.length})</option>
                  <option value="dir_duplicate">
                    仅看同名目录 ({dupSummary?.duplicate_dir_groups ?? 0})
                  </option>
                  <option value="file_size_mismatch">
                    同名但大小不同 ({dupSummary?.duplicate_file_mismatch_groups ?? 0})
                  </option>
                  <option value="file_has_zero_byte">
                    含 0B 空文件 ({dupSummary?.duplicate_file_zero_groups ?? 0})
                  </option>
                  <option value="file_identical">
                    内容完全一致 ({dupSummary?.duplicate_file_identical_groups ?? 0})
                  </option>
                </select>
              </div>
            }
            right={
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => loadDuplicates(dupDriveId)}
                  className={btnSecondaryCls}
                >
                  <RefreshCw className="h-3.5 w-3.5" /> 重新扫描
                </button>
                <button
                  type="button"
                  disabled={!dupDriveId}
                  onClick={() => {
                    setDedupeReport(null);
                    setShowDedupeModal(true);
                  }}
                  className={btnPrimaryCls}
                >
                  <Layers className="h-3.5 w-3.5" /> 一键整合（合并与去重）
                </button>
              </div>
            }
          />

          {dupSummary && (
            <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 gap-2.5">
              <button
                type="button"
                onClick={() => setDupFilter('dir_duplicate')}
                className="text-left rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 hover:border-blue-400 transition-colors"
              >
                <div className="text-[11px] text-ink-muted">同名目录（优先合并）</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-blue-600 dark:text-blue-400">
                  {dupSummary.duplicate_dir_groups}
                </div>
              </button>
              <button
                type="button"
                onClick={() => setDupFilter('file_identical')}
                className="text-left rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 hover:border-emerald-400 transition-colors"
              >
                <div className="text-[11px] text-ink-muted">同名同大小文件</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-emerald-600 dark:text-emerald-400">
                  {dupSummary.duplicate_file_identical_groups}
                </div>
              </button>
              <button
                type="button"
                onClick={() => setDupFilter('file_size_mismatch')}
                className="text-left rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 hover:border-rose-400 transition-colors"
              >
                <div className="text-[11px] text-ink-muted">同名但大小不同</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-rose-600 dark:text-rose-400">
                  {dupSummary.duplicate_file_mismatch_groups}
                </div>
              </button>
              <button
                type="button"
                onClick={() => setDupFilter('file_has_zero_byte')}
                className="text-left rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 hover:border-amber-400 transition-colors"
              >
                <div className="text-[11px] text-ink-muted">重名含 0B 空文件</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-amber-600 dark:text-amber-400">
                  {dupSummary.duplicate_file_zero_groups}
                </div>
              </button>
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2">
                <div className="text-[11px] text-ink-muted">全盘 0B 空文件</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-slate-700 dark:text-zinc-200">
                  {dupSummary.standalone_zero_byte_files}
                </div>
              </div>
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2">
                <div className="text-[11px] text-ink-muted">全盘空目录</div>
                <div className="mt-0.5 font-mono text-lg font-semibold text-slate-700 dark:text-zinc-200">
                  {dupSummary.empty_dirs}
                </div>
              </div>
            </div>
          )}

          <DuplicatesTable
            groups={filteredDuplicates}
            totalLoaded={duplicates.length}
            loading={loadingDup}
          />
        </div>
  );
}
