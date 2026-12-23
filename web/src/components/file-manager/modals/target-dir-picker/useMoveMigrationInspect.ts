import { useCallback, useEffect, useRef, useState } from 'react';
import type {
  FmListResp,
  FmMoveInspectResp,
  FmMoveMigrationOpts,
  FmStorageMedium,
  LocalMoveConflictPolicy,
  NonTaskStrmMode,
} from '../../../../types/filemanager';
import { fileManagerApi } from '../../../../api/filemanager';
import type { TargetDirPickerAction } from './targetDirPickerTypes';

export interface UseMoveMigrationInspectParams {
  action: TargetDirPickerAction;
  srcMedium?: string;
  srcDriveId?: string;
  itemIds?: string[];
  activeMedium?: FmStorageMedium;
  listing: FmListResp | null;
  listingMatchesMedium: boolean;
}

export interface MoveMigrationState {
  eligible: boolean;
  inspecting: boolean;
  inspect: FmMoveInspectResp | null;
  enabled: boolean;
  setEnabled: (v: boolean) => void;
  conflictPolicy: LocalMoveConflictPolicy;
  setConflictPolicy: (v: LocalMoveConflictPolicy) => void;
  strmMode: NonTaskStrmMode;
  setStrmMode: (v: NonTaskStrmMode) => void;
  customSrcLocalDir: string;
  setCustomSrcLocalDir: (v: string) => void;
  customDstLocalDir: string;
  setCustomDstLocalDir: (v: string) => void;
  rewriteFromPrefix: string;
  setRewriteFromPrefix: (v: string) => void;
  rewriteToPrefix: string;
  setRewriteToPrefix: (v: string) => void;
  refreshEmby: boolean;
  setRefreshEmby: (v: boolean) => void;
  refreshRclone: boolean;
  setRefreshRclone: (v: boolean) => void;
  buildMigrationOpts: () => FmMoveMigrationOpts | undefined;
}

export function useMoveMigrationInspect({
  action,
  srcMedium,
  srcDriveId,
  itemIds,
  activeMedium,
  listing,
  listingMatchesMedium,
}: UseMoveMigrationInspectParams): MoveMigrationState {
  const eligible = Boolean(
    action === 'move' &&
    srcMedium === 'gdrive' &&
    srcDriveId &&
    itemIds &&
    itemIds.length > 0 &&
    activeMedium?.medium === 'gdrive' &&
    activeMedium.drive_id
  );

  const [inspecting, setInspecting] = useState(false);
  const [inspect, setInspect] = useState<FmMoveInspectResp | null>(null);
  const [enabled, setEnabledState] = useState(false);
  const userTouchedRef = useRef(false);
  const userTouchedStrmModeRef = useRef(false);
  const [conflictPolicy, setConflictPolicy] = useState<LocalMoveConflictPolicy>('skip_existing');
  const [strmMode, setStrmModeState] = useState<NonTaskStrmMode>('regenerate_by_task');
  const [customSrcLocalDir, setCustomSrcLocalDir] = useState('');
  const [customDstLocalDir, setCustomDstLocalDir] = useState('');
  const [rewriteFromPrefix, setRewriteFromPrefix] = useState('');
  const [rewriteToPrefix, setRewriteToPrefix] = useState('');
  const [refreshEmby, setRefreshEmby] = useState(true);
  const [refreshRclone, setRefreshRclone] = useState(true);

  const setEnabled = useCallback((v: boolean) => {
    userTouchedRef.current = true;
    setEnabledState(v);
  }, []);

  const setStrmMode = useCallback((v: NonTaskStrmMode) => {
    userTouchedStrmModeRef.current = true;
    setStrmModeState(v);
  }, []);

  const dstDriveId = activeMedium?.drive_id || '';
  const dstFolderId = listingMatchesMedium && listing ? listing.current_id : '';
  const dstPath = listingMatchesMedium && listing ? listing.current_path : '';
  const itemIdsKey = itemIds ? itemIds.join(',') : '';

  useEffect(() => {
    if (!eligible || !listingMatchesMedium || !listing) {
      setInspect(null);
      setInspecting(false);
      return;
    }
    const ctrl = new AbortController();
    const timer = window.setTimeout(() => {
      setInspecting(true);
      fileManagerApi
        .fmInspectMove(
          {
            src_drive_id: srcDriveId || '',
            item_ids: itemIds || [],
            dst_drive_id: dstDriveId,
            dst_folder_id: dstFolderId,
            dst_path: dstPath,
            custom_src_local_dir: customSrcLocalDir.trim() || undefined,
            custom_dst_local_dir: customDstLocalDir.trim() || undefined,
          },
          { signal: ctrl.signal }
        )
        .then((res) => {
          if (ctrl.signal.aborted) return;
          if (!res || typeof res !== 'object' || !('default_enabled' in res)) {
            setInspect(null);
            return;
          }
          setInspect(res);
          if (!userTouchedRef.current) {
            setEnabledState(Boolean(res.default_enabled));
          }
          if (!userTouchedStrmModeRef.current) {
            setStrmModeState(
              res.suggested_strm_mode || (res.dst_task ? 'regenerate_by_task' : 'meta_only')
            );
          }
        })
        .catch(() => {
          if (!ctrl.signal.aborted) {
            setInspect(null);
          }
        })
        .finally(() => {
          if (!ctrl.signal.aborted) {
            setInspecting(false);
          }
        });
    }, 150);

    return () => {
      window.clearTimeout(timer);
      ctrl.abort();
    };
  }, [
    eligible,
    listingMatchesMedium,
    listing,
    srcDriveId,
    itemIds,
    itemIdsKey,
    dstDriveId,
    dstFolderId,
    dstPath,
    customSrcLocalDir,
    customDstLocalDir,
  ]);

  const buildMigrationOpts = useCallback((): FmMoveMigrationOpts | undefined => {
    if (!eligible || !enabled) return undefined;
    return {
      enabled: true,
      conflict_policy: conflictPolicy,
      strm_mode: inspect?.dst_task ? 'regenerate_by_task' : strmMode,
      custom_src_local_dir: customSrcLocalDir.trim() || undefined,
      custom_dst_local_dir: customDstLocalDir.trim() || undefined,
      strm_rewrite_from_prefix:
        strmMode === 'rewrite_prefix' ? rewriteFromPrefix.trim() || undefined : undefined,
      strm_rewrite_to_prefix:
        strmMode === 'rewrite_prefix' ? rewriteToPrefix.trim() || undefined : undefined,
      refresh_emby: refreshEmby,
      refresh_rclone: refreshRclone,
    };
  }, [
    eligible,
    enabled,
    conflictPolicy,
    inspect?.dst_task,
    strmMode,
    customSrcLocalDir,
    customDstLocalDir,
    rewriteFromPrefix,
    rewriteToPrefix,
    refreshEmby,
    refreshRclone,
  ]);

  return {
    eligible,
    inspecting,
    inspect,
    enabled,
    setEnabled,
    conflictPolicy,
    setConflictPolicy,
    strmMode,
    setStrmMode,
    customSrcLocalDir,
    setCustomSrcLocalDir,
    customDstLocalDir,
    setCustomDstLocalDir,
    rewriteFromPrefix,
    setRewriteFromPrefix,
    rewriteToPrefix,
    setRewriteToPrefix,
    refreshEmby,
    setRefreshEmby,
    refreshRclone,
    setRefreshRclone,
    buildMigrationOpts,
  };
}
