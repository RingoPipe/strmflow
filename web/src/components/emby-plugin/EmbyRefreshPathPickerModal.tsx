import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { fileManagerApi } from '../../api/filemanager';
import { type EmbyForceRefreshInspectResp, integrationsApi } from '../../api/integrations';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import type { FmListResp, FmStorageMedium } from '../../types/filemanager';
import { getErrorMessage } from '../../utils/error';
import { FILE_NAME_COLLATOR } from '../file-manager/hooks/filePaneEntries';
import { TargetDirBrowserView } from '../file-manager/modals/target-dir-picker/TargetDirBrowserView';
import { isListingForMedium } from '../file-manager/modals/target-dir-picker/targetDirPickerTypes';
import { FieldSelect, FormField } from '../ui/FormControls';
import { Modal } from '../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls, selectCls } from '../ui/styles';
import { EmbyMetaInspectBanner } from './EmbyMetaInspectBanner';

export interface EmbyRefreshPathPickerModalProps {
  open?: boolean;
  onClose: () => void;
  onSelectPath: (path: string) => void;
}

export function EmbyRefreshPathPickerModal({
  open = true,
  onClose,
  onSelectPath,
}: EmbyRefreshPathPickerModalProps) {
  const [media, setMedia] = useState<FmStorageMedium[]>([]);
  const [mediaErr, setMediaErr] = useState('');
  const [selectedMediumId, setSelectedMediumId] = useState('');
  const [listing, setListing] = useState<FmListResp | null>(null);
  const [searchQuery, setSearchQuery] = useState('');
  const [listErr, setListErr] = useState('');
  const [inspectResult, setInspectResult] = useState<EmbyForceRefreshInspectResp | null>(null);
  const [inspectLoading, setInspectLoading] = useState(false);
  const [inspectErr, setInspectErr] = useState('');

  const {
    loading: listLoading,
    run: runList,
    cancel: cancelList,
  } = useAbortableRequest({
    initialLoading: true,
  });

  useEffect(() => {
    if (!open) return;
    const ctrl = new AbortController();
    setMediaErr('');
    void fileManagerApi
      .fmListMedia({ signal: ctrl.signal })
      .then((list) => {
        if (ctrl.signal.aborted) return;
        setMedia(list);
        const preferred = list.find((m) => m.medium === 'local') || list[0];
        setSelectedMediumId((prev) =>
          prev && list.some((m) => m.id === prev) ? prev : preferred?.id || ''
        );
      })
      .catch((e: unknown) => {
        if (ctrl.signal.aborted) return;
        setMediaErr(getErrorMessage(e, '加载存储介质失败'));
      });
    return () => ctrl.abort();
  }, [open]);

  const activeMedium = useMemo(
    () => media.find((m) => m.id === selectedMediumId) || media[0],
    [media, selectedMediumId]
  );

  const loadDir = useCallback(
    (m: FmStorageMedium, path?: string, folderId?: string) => {
      setListing(null);
      setListErr('');
      return runList(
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
          onSuccess: (res) => setListing(res),
          onError: (e) => setListErr(getErrorMessage(e, '加载目录失败')),
        }
      );
    },
    [runList]
  );

  const activeMediumId = activeMedium?.id;
  const activeMediumRef = useRef(activeMedium);
  activeMediumRef.current = activeMedium;

  useEffect(() => {
    const medium = activeMediumRef.current;
    if (activeMediumId && medium && medium.id === activeMediumId) {
      void loadDir(medium);
    } else {
      cancelList();
      setListing(null);
    }
  }, [activeMediumId, cancelList, loadDir]);

  const listingMatchesMedium = isListingForMedium(activeMedium, listing);
  const currentPath = listingMatchesMedium && listing ? listing.current_path : '';

  useEffect(() => {
    if (!open || !currentPath) {
      setInspectResult(null);
      setInspectErr('');
      setInspectLoading(false);
      return;
    }
    const ctrl = new AbortController();
    setInspectLoading(true);
    setInspectErr('');
    const timer = window.setTimeout(() => {
      void integrationsApi
        .inspectEmbyForceRefresh(currentPath, { signal: ctrl.signal })
        .then((res) => {
          if (ctrl.signal.aborted) return;
          setInspectResult(res);
          setInspectLoading(false);
        })
        .catch((e: unknown) => {
          if (ctrl.signal.aborted) return;
          setInspectResult(null);
          setInspectErr(getErrorMessage(e, '探测失败'));
          setInspectLoading(false);
        });
    }, 150);
    return () => {
      window.clearTimeout(timer);
      ctrl.abort();
    };
  }, [open, currentPath]);

  const sortedDirs = useMemo(
    () =>
      (listing?.entries || [])
        .filter((e) => e.is_dir)
        .sort((a, b) => FILE_NAME_COLLATOR.compare(a.name, b.name)),
    [listing]
  );
  const dirs = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return sortedDirs;
    return sortedDirs.filter((d) => d.name.toLowerCase().includes(q));
  }, [sortedDirs, searchQuery]);

  const handleMediumChange = (nextId: string) => {
    setListing(null);
    setListErr('');
    setSearchQuery('');
    setSelectedMediumId(nextId);
  };

  const handleNavigate = (path: string, folderId: string) => {
    setSearchQuery('');
    if (activeMedium) {
      void loadDir(activeMedium, path, folderId);
    }
  };

  const handleConfirm = () => {
    if (!currentPath) return;
    onSelectPath(currentPath);
    onClose();
  };

  return (
    <Modal
      open={open}
      title="选择刷新目录（本地 STRM 或网盘）"
      widthCls="max-w-2xl"
      onClose={onClose}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <div className="text-xs font-mono text-ink-muted truncate">
            当前目录：{currentPath || '-'}
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button type="button" onClick={onClose} className={btnSecondaryCls}>
              取消
            </button>
            <button
              type="button"
              disabled={listLoading || !currentPath}
              onClick={handleConfirm}
              className={btnPrimaryCls}
            >
              选定此目录
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-3">
        <FormField label="浏览位置">
          <FieldSelect
            value={selectedMediumId}
            onChange={(e) => handleMediumChange(e.target.value)}
            className={selectCls}
          >
            {media.map((m) => (
              <option key={m.id} value={m.id}>
                {m.medium === 'gdrive' ? '[网盘] ' : '[本地] '}
                {m.label} ({m.subtitle})
              </option>
            ))}
          </FieldSelect>
        </FormField>

        <TargetDirBrowserView
          listing={listing}
          dirs={dirs}
          totalDirCount={sortedDirs.length}
          searchQuery={searchQuery}
          loading={listLoading}
          err={mediaErr || listErr}
          onSearchChange={setSearchQuery}
          onNavigate={handleNavigate}
        />

        {currentPath && (
          <EmbyMetaInspectBanner
            inspect={inspectResult}
            loading={inspectLoading}
            error={inspectErr}
            compact
          />
        )}
      </div>
    </Modal>
  );
}
