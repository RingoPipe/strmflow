import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronRight, Folder, Loader2 } from 'lucide-react';
import type { FmListResp, FmStorageMedium } from '../../../types/filemanager';
import { fileManagerApi } from '../../../api/filemanager';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
import { AlertBanner } from '../../ui/AlertBanner';
import { FieldSelect, FormField } from '../../ui/FormControls';
import { Modal } from '../../ui/Modal';
import { SkeletonListRows } from '../../ui/Status';
import { btnPrimaryCls, btnSecondaryCls, selectCls } from '../../ui/styles';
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
  const { loading, run, cancel } = useAbortableRequest({ initialLoading: Boolean(activeMedium) });
  const [submitting, setSubmitting] = useState(false);
  const [err, setErr] = useState('');

  const loadDir = useCallback(
    (m: FmStorageMedium, path?: string, folderId?: string) => {
      setListing(null);
      setErr('');
      return run(
        (signal) =>
          fileManagerApi.fmList(
            {
              medium: m.medium,
              drive_id: m.drive_id,
              path: m.medium === 'local' ? path || m.root_path : '',
              folder_id: m.medium === 'gdrive' ? folderId || '' : '',
            },
            { signal }
          ),
        {
          onSuccess: (res) => {
            setListing(res);
          },
          onError: (e) => {
            setErr(getErrorMessage(e, '加载目标目录失败'));
          },
        }
      );
    },
    [run]
  );

  const activeMediumId = activeMedium?.id;
  const activeMediumRef = useRef(activeMedium);
  activeMediumRef.current = activeMedium;

  useEffect(() => {
    const medium = activeMediumRef.current;
    if (activeMediumId && medium && medium.id === activeMediumId) {
      void loadDir(medium);
    } else {
      cancel();
      setListing(null);
    }
  }, [activeMediumId, cancel, loadDir]);

  const listingMatchesMedium = Boolean(
    activeMedium &&
    listing &&
    listing.medium === activeMedium.medium &&
    (listing.drive_id || '') === (activeMedium.drive_id || '')
  );

  const dirs = (listing?.entries || []).filter((e) => e.is_dir);

  const handleConfirm = async () => {
    if (!activeMedium || !listing || loading || !listingMatchesMedium) return;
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
            目标：{listingMatchesMedium && listing ? listing.current_path : '-'}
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
              disabled={submitting || loading || !listingMatchesMedium || activeMedium?.read_only}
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
        <FormField label="目标存储介质">
          <FieldSelect
            value={selectedMediumId}
            onChange={(e) => {
              setListing(null);
              setErr('');
              setSelectedMediumId(e.target.value);
            }}
            className={selectCls}
          >
            {media.map((m) => (
              <option key={m.id} value={m.id} disabled={m.read_only}>
                {m.medium === 'gdrive' ? '[网盘] ' : '[本地] '}
                {m.label} ({m.subtitle}){m.read_only ? ' [只读]' : ''}
              </option>
            ))}
          </FieldSelect>
        </FormField>

        {listing && (
          <div className="flex flex-wrap items-center gap-1 rounded-md bg-surface-subtle/70 border border-border-default px-2.5 py-1.5 text-xs">
            {listing.breadcrumbs.map((b, i) => (
              <React.Fragment key={`${b.id}-${i}`}>
                {i > 0 && <ChevronRight className="h-3 w-3 text-ink-muted" />}
                <button
                  type="button"
                  onClick={() => activeMedium && void loadDir(activeMedium, b.path, b.id)}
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
                onClick={() => activeMedium && void loadDir(activeMedium, d.path, d.id)}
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
      </div>
    </Modal>
  );
}
