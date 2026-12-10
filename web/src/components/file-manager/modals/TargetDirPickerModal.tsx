import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronRight, Folder, Loader2 } from 'lucide-react';
import type { FmListResp, FmStorageMedium } from '../../../types';
import { fileManagerApi } from '../../../api/filemanager';
import { Modal, btnPrimaryCls, btnSecondaryCls, selectCls } from '../../UiPrimitives';
import { getErrorMessage } from '../../../utils/error';

export function TargetDirPickerModal({
  open = true,
  action,
  itemCount,
  media,
  initialMediumId,
  onClose,
  onConfirm,
}: {
  open?: boolean;
  action: 'copy' | 'move';
  itemCount: number;
  media: FmStorageMedium[];
  initialMediumId?: string;
  onClose: () => void;
  onConfirm: (target: {
    medium: string;
    drive_id: string;
    path: string;
    folder_id: string;
  }) => Promise<void>;
}) {
  const writableMedia = useMemo(() => media.filter((m) => !m.read_only), [media]);
  const [selectedMediumId, setSelectedMediumId] = useState(
    () =>
      writableMedia.find((m) => m.id === initialMediumId)?.id ||
      writableMedia[0]?.id ||
      media[0]?.id ||
      ''
  );
  const activeMedium = useMemo(
    () => media.find((m) => m.id === selectedMediumId) || media[0],
    [media, selectedMediumId]
  );

  const [listing, setListing] = useState<FmListResp | null>(null);
  const [loading, setLoading] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [err, setErr] = useState('');

  const loadDir = useCallback(async (m: FmStorageMedium, path?: string, folderId?: string) => {
    setLoading(true);
    setErr('');
    try {
      const res = await fileManagerApi.fmList({
        medium: m.medium,
        drive_id: m.drive_id,
        path: m.medium === 'local' ? path || m.root_path : '',
        folder_id: m.medium === 'gdrive' ? folderId || '' : '',
      });
      setListing(res);
    } catch (e: unknown) {
      setErr(getErrorMessage(e, '加载目标目录失败'));
    } finally {
      setLoading(false);
    }
  }, []);

  const activeMediumId = activeMedium?.id;
  const activeMediumRef = useRef(activeMedium);
  activeMediumRef.current = activeMedium;

  useEffect(() => {
    const medium = activeMediumRef.current;
    if (activeMediumId && medium && medium.id === activeMediumId) {
      void loadDir(medium);
    }
  }, [activeMediumId, loadDir]);

  const dirs = (listing?.entries || []).filter((e) => e.is_dir);

  const handleConfirm = async () => {
    if (!activeMedium || !listing) return;
    setSubmitting(true);
    try {
      await onConfirm({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        path: listing.current_path,
        folder_id: listing.current_id,
      });
      onClose();
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      title={`${action === 'move' ? '移动' : '复制'} ${itemCount} 个项目到目标位置`}
      widthCls="max-w-2xl"
      onClose={() => !submitting && onClose()}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <div className="text-xs font-mono text-ink-muted truncate">
            目标：{listing?.current_path || '-'}
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={onClose}
              disabled={submitting}
              className={btnSecondaryCls}
            >
              取消
            </button>
            <button
              type="button"
              disabled={submitting || !listing || activeMedium?.read_only}
              onClick={() => void handleConfirm()}
              className={btnPrimaryCls}
            >
              {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              确定{action === 'move' ? '移动' : '复制'}到此目录
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-3">
        <div>
          <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
            目标存储介质
          </label>
          <select
            value={selectedMediumId}
            onChange={(e) => setSelectedMediumId(e.target.value)}
            className={selectCls}
          >
            {media.map((m) => (
              <option key={m.id} value={m.id} disabled={m.read_only}>
                {m.medium === 'gdrive' ? '[网盘] ' : '[本地] '}
                {m.label} ({m.subtitle}){m.read_only ? ' [只读]' : ''}
              </option>
            ))}
          </select>
        </div>

        {listing && (
          <div className="flex flex-wrap items-center gap-1 rounded-md bg-slate-50 dark:bg-zinc-900/70 border border-slate-200 dark:border-zinc-800 px-2.5 py-1.5 text-xs">
            {listing.breadcrumbs.map((b, i) => (
              <React.Fragment key={`${b.id}-${i}`}>
                {i > 0 && <ChevronRight className="h-3 w-3 text-ink-muted" />}
                <button
                  type="button"
                  onClick={() => activeMedium && void loadDir(activeMedium, b.path, b.id)}
                  className="hover:text-blue-600 dark:hover:text-blue-400 font-medium text-slate-700 dark:text-zinc-300"
                >
                  {b.name}
                </button>
              </React.Fragment>
            ))}
          </div>
        )}

        {err && <div className="text-xs text-red-600 dark:text-red-400">{err}</div>}

        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 max-h-64 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
          {loading ? (
            <div className="py-10 text-center text-xs text-ink-muted">加载目录中...</div>
          ) : dirs.length === 0 ? (
            <div className="py-10 text-center text-xs text-ink-muted">
              当前目录下没有子文件夹，可直接放到这里
            </div>
          ) : (
            dirs.map((d) => (
              <button
                key={d.id}
                type="button"
                onClick={() => activeMedium && void loadDir(activeMedium, d.path, d.id)}
                className="w-full flex items-center justify-between px-3.5 py-2.5 text-left text-xs hover:bg-slate-50 dark:hover:bg-zinc-800/70 transition-colors"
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
      </div>
    </Modal>
  );
}
