import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { authApi } from '../../../api/auth';
import { isAbortError } from '../../../api/client';
import { useIsMobile } from '../../../hooks/useMediaQuery';
import { useUnsavedChangesGuard } from '../../../hooks/useUnsavedChangesGuard';
import { registerSessionResetHandler } from '../../../stores/sessionResetRegistry';
import { notify } from '../../../stores/toastStore';
import type {
  DashboardDeviceProfile,
  DashboardLayoutConfig,
  DashboardPresetId,
  DashboardWidgetInstance,
  DashboardWidgetSize,
  DashboardWidgetType,
} from '../../../types/dashboardLayout';
import { getErrorMessage } from '../../../utils/error';
import {
  deriveMobileFromDesktop,
  insertWidgetAt,
  moveWidgetByStep,
  removeWidgetByUid,
  reorderWidgetByUid,
  updateWidgetSize,
  updateWidgetVariant,
} from './layoutPacker';
import { getDefaultDashboardLayout, getPresetWidgetsForProfile } from './layoutPresets';
import {
  areDashboardLayoutsEqual,
  clearDashboardLayoutStorage,
  exportDashboardLayoutJson,
  loadDashboardLayout,
  sanitizeDashboardLayout,
  saveDashboardLayout,
} from './layoutStorage';
import { createWidgetInstance, getWidgetMeta } from './widgetRegistry';

let cachedServerLayout: DashboardLayoutConfig | null = null;
let layoutCacheEpoch = 0;

export function resetDashboardLayoutCache() {
  cachedServerLayout = null;
  layoutCacheEpoch += 1;
  clearDashboardLayoutStorage();
}

registerSessionResetHandler(resetDashboardLayoutCache);

export interface DashboardLayoutController {
  isEditing: boolean;
  saving: boolean;
  isMobileViewport: boolean;
  activeProfile: DashboardDeviceProfile;
  activeWidgets: DashboardWidgetInstance[];
  savedLayout: DashboardLayoutConfig;
  draftLayout: DashboardLayoutConfig;
  isDirty: boolean;
  announcement: string;
  enterEdit: () => void;
  saveAndExit: () => Promise<void>;
  discardAndExit: () => void;
  setEditingProfile: (profile: DashboardDeviceProfile) => void;
  applyPreset: (presetId: DashboardPresetId) => void;
  clearActiveProfile: () => void;
  syncMobileFromDesktop: () => void;
  addWidget: (type: DashboardWidgetType, insertIndex?: number) => void;
  removeWidget: (uid: string) => void;
  moveWidgetStep: (uid: string, delta: -1 | 1) => void;
  reorderWidget: (uid: string, targetIndex: number) => void;
  setWidgetSize: (uid: string, size: DashboardWidgetSize) => void;
  setWidgetVariant: (uid: string, variant: string) => void;
  importLayout: (nextLayout: DashboardLayoutConfig) => void;
  getExportJson: () => string;
}

export function useDashboardLayout(): DashboardLayoutController {
  const isMobileViewport = useIsMobile();
  const viewportProfile: DashboardDeviceProfile = isMobileViewport ? 'mobile' : 'desktop';

  const [savedLayout, setSavedLayout] = useState<DashboardLayoutConfig>(
    () => cachedServerLayout ?? loadDashboardLayout()
  );
  const [draftLayout, setDraftLayout] = useState<DashboardLayoutConfig>(() => savedLayout);
  const [isEditing, setIsEditing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [editingProfile, setEditingProfileState] =
    useState<DashboardDeviceProfile>(viewportProfile);
  const [announcement, setAnnouncement] = useState('');

  const isEditingRef = useRef(isEditing);
  isEditingRef.current = isEditing;
  const savingRef = useRef(saving);
  savingRef.current = saving;
  const mountedRef = useRef(true);
  const fetchAbortRef = useRef<AbortController | null>(null);

  const syncFromServer = useCallback(async () => {
    fetchAbortRef.current?.abort();
    const controller = new AbortController();
    fetchAbortRef.current = controller;
    const epoch = layoutCacheEpoch;

    try {
      const res = await authApi.getDashboardLayout({
        signal: controller.signal,
      });
      if (
        !mountedRef.current ||
        controller.signal.aborted ||
        epoch !== layoutCacheEpoch ||
        isEditingRef.current
      ) {
        return;
      }
      const normalized = res?.layout
        ? sanitizeDashboardLayout(res.layout)
        : getDefaultDashboardLayout();
      cachedServerLayout = normalized;
      if (res?.layout) {
        saveDashboardLayout(normalized);
      } else {
        clearDashboardLayoutStorage();
      }
      setSavedLayout((prev) => (areDashboardLayoutsEqual(prev, normalized) ? prev : normalized));
      setDraftLayout((prev) => (areDashboardLayoutsEqual(prev, normalized) ? prev : normalized));
    } catch (err: unknown) {
      if (isAbortError(err)) return;
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    void syncFromServer();

    const handleVisibilityChange = () => {
      if (document.visibilityState === 'visible' && !isEditingRef.current) {
        void syncFromServer();
      }
    };
    document.addEventListener('visibilitychange', handleVisibilityChange);

    return () => {
      mountedRef.current = false;
      fetchAbortRef.current?.abort();
      fetchAbortRef.current = null;
      document.removeEventListener('visibilitychange', handleVisibilityChange);
    };
  }, [syncFromServer]);

  const activeProfile: DashboardDeviceProfile = isEditing ? editingProfile : viewportProfile;
  const currentLayout = isEditing ? draftLayout : savedLayout;
  const activeWidgets = currentLayout[activeProfile];
  const isDirty = useMemo(
    () => isEditing && !areDashboardLayoutsEqual(draftLayout, savedLayout),
    [draftLayout, isEditing, savedLayout]
  );

  useUnsavedChangesGuard(isDirty, {
    label: '仪表盘布局',
    message: '仪表盘布局有未保存的编排改动。如果现在离开，未保存的编排将会丢失。',
  });

  const updateActiveList = useCallback(
    (updater: (list: readonly DashboardWidgetInstance[]) => DashboardWidgetInstance[]) => {
      setDraftLayout((prev) => ({
        ...prev,
        [editingProfile]: updater(prev[editingProfile]),
      }));
    },
    [editingProfile]
  );

  const enterEdit = useCallback(() => {
    fetchAbortRef.current?.abort();
    fetchAbortRef.current = null;
    setDraftLayout(savedLayout);
    setEditingProfileState(viewportProfile);
    setIsEditing(true);
    setAnnouncement('已进入仪表盘自定义编排模式');
  }, [savedLayout, viewportProfile]);

  const saveAndExit = useCallback(async () => {
    if (savingRef.current) return;
    if (areDashboardLayoutsEqual(draftLayout, savedLayout)) {
      setIsEditing(false);
      setAnnouncement('已退出编排模式');
      return;
    }

    fetchAbortRef.current?.abort();
    fetchAbortRef.current = null;
    const saveEpoch = (layoutCacheEpoch += 1);
    const sanitizedDraft = sanitizeDashboardLayout(draftLayout);
    savingRef.current = true;
    setSaving(true);
    try {
      const res = await authApi.saveDashboardLayout(sanitizedDraft);
      if (!mountedRef.current || saveEpoch !== layoutCacheEpoch) {
        return;
      }
      const persisted = res?.layout ? sanitizeDashboardLayout(res.layout) : sanitizedDraft;
      cachedServerLayout = persisted;
      saveDashboardLayout(persisted);
      setSavedLayout(persisted);
      setDraftLayout(persisted);
      setIsEditing(false);
      setAnnouncement('已将仪表盘布局同步保存至服务端');
      notify('success', '仪表盘布局已保存并同步至所有设备');
    } catch (err: unknown) {
      if (mountedRef.current && saveEpoch === layoutCacheEpoch) {
        notify('error', `保存仪表盘布局失败：${getErrorMessage(err)}`);
      }
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  }, [draftLayout, savedLayout]);

  const discardAndExit = useCallback(() => {
    if (savingRef.current) return;
    setDraftLayout(savedLayout);
    setIsEditing(false);
    setAnnouncement('已放弃未保存的布局修改');
  }, [savedLayout]);

  const setEditingProfile = useCallback((profile: DashboardDeviceProfile) => {
    setEditingProfileState(profile);
    setAnnouncement(profile === 'desktop' ? '已切换至桌面端布局画布' : '已切换至手机端布局画布');
  }, []);

  const applyPreset = useCallback(
    (presetId: DashboardPresetId) => {
      setDraftLayout((prev) => ({
        ...prev,
        [editingProfile]: getPresetWidgetsForProfile(presetId, editingProfile),
      }));
      setAnnouncement('已应用预设布局方案');
    },
    [editingProfile]
  );

  const clearActiveProfile = useCallback(() => {
    updateActiveList(() => []);
    setAnnouncement('已清空当前画布上的全部组件');
  }, [updateActiveList]);

  const syncMobileFromDesktop = useCallback(() => {
    setDraftLayout((prev) => ({
      ...prev,
      mobile: deriveMobileFromDesktop(prev.desktop),
    }));
    setAnnouncement('已根据桌面端布局生成手机端精简编排');
    notify('success', '已同步桌面端组件到手机端画布');
  }, []);

  const addWidget = useCallback(
    (type: DashboardWidgetType, insertIndex?: number) => {
      const meta = getWidgetMeta(type);
      updateActiveList((list) => {
        const instance = createWidgetInstance(type, editingProfile);
        const index = insertIndex !== undefined ? insertIndex : list.length;
        return insertWidgetAt(list, instance, index);
      });
      setAnnouncement(`已添加组件：${meta.name}`);
    },
    [editingProfile, updateActiveList]
  );

  const removeWidget = useCallback(
    (uid: string) => {
      const target = draftLayout[editingProfile].find((item) => item.uid === uid);
      updateActiveList((list) => removeWidgetByUid(list, uid));
      if (target) {
        setAnnouncement(`已移除组件：${getWidgetMeta(target.type).name}`);
      }
    },
    [draftLayout, editingProfile, updateActiveList]
  );

  const moveWidgetStep = useCallback(
    (uid: string, delta: -1 | 1) => {
      const target = draftLayout[editingProfile].find((item) => item.uid === uid);
      updateActiveList((list) => moveWidgetByStep(list, uid, delta));
      if (target) {
        setAnnouncement(`已将${getWidgetMeta(target.type).name}${delta < 0 ? '向前' : '向后'}移动`);
      }
    },
    [draftLayout, editingProfile, updateActiveList]
  );

  const reorderWidget = useCallback(
    (uid: string, targetIndex: number) => {
      updateActiveList((list) => reorderWidgetByUid(list, uid, targetIndex));
    },
    [updateActiveList]
  );

  const setWidgetSize = useCallback(
    (uid: string, size: DashboardWidgetSize) => {
      if (editingProfile === 'mobile') return;
      updateActiveList((list) => updateWidgetSize(list, uid, size));
    },
    [editingProfile, updateActiveList]
  );

  const setWidgetVariant = useCallback(
    (uid: string, variant: string) => {
      updateActiveList((list) => updateWidgetVariant(list, uid, variant));
    },
    [updateActiveList]
  );

  const importLayout = useCallback((nextLayout: DashboardLayoutConfig) => {
    setDraftLayout(nextLayout);
    setAnnouncement('已导入仪表盘布局配置，请确认后保存');
  }, []);

  const getExportJson = useCallback(
    () => exportDashboardLayoutJson(isEditing ? draftLayout : savedLayout),
    [draftLayout, isEditing, savedLayout]
  );

  return {
    isEditing,
    saving,
    isMobileViewport,
    activeProfile,
    activeWidgets,
    savedLayout,
    draftLayout,
    isDirty,
    announcement,
    enterEdit,
    saveAndExit,
    discardAndExit,
    setEditingProfile,
    applyPreset,
    clearActiveProfile,
    syncMobileFromDesktop,
    addWidget,
    removeWidget,
    moveWidgetStep,
    reorderWidget,
    setWidgetSize,
    setWidgetVariant,
    importLayout,
    getExportJson,
  };
}
