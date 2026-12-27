import { useCallback, useMemo, useState } from 'react';
import { useIsMobile } from '../../../hooks/useMediaQuery';
import { useUnsavedChangesGuard } from '../../../hooks/useUnsavedChangesGuard';
import { notify } from '../../../stores/toastStore';
import type {
  DashboardDeviceProfile,
  DashboardLayoutConfig,
  DashboardPresetId,
  DashboardWidgetInstance,
  DashboardWidgetSize,
  DashboardWidgetType,
} from '../../../types/dashboardLayout';
import {
  deriveMobileFromDesktop,
  insertWidgetAt,
  moveWidgetByStep,
  removeWidgetByUid,
  reorderWidgetByUid,
  updateWidgetSize,
  updateWidgetVariant,
} from './layoutPacker';
import { getPresetWidgetsForProfile } from './layoutPresets';
import {
  areDashboardLayoutsEqual,
  exportDashboardLayoutJson,
  loadDashboardLayout,
  saveDashboardLayout,
} from './layoutStorage';
import { createWidgetInstance, getWidgetMeta } from './widgetRegistry';

export interface DashboardLayoutController {
  isEditing: boolean;
  isMobileViewport: boolean;
  activeProfile: DashboardDeviceProfile;
  activeWidgets: DashboardWidgetInstance[];
  savedLayout: DashboardLayoutConfig;
  draftLayout: DashboardLayoutConfig;
  isDirty: boolean;
  announcement: string;
  enterEdit: () => void;
  saveAndExit: () => void;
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

  const [savedLayout, setSavedLayout] = useState<DashboardLayoutConfig>(() =>
    loadDashboardLayout()
  );
  const [draftLayout, setDraftLayout] = useState<DashboardLayoutConfig>(() => savedLayout);
  const [isEditing, setIsEditing] = useState(false);
  const [editingProfile, setEditingProfileState] =
    useState<DashboardDeviceProfile>(viewportProfile);
  const [announcement, setAnnouncement] = useState('');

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
    setDraftLayout(savedLayout);
    setEditingProfileState(viewportProfile);
    setIsEditing(true);
    setAnnouncement('已进入仪表盘自定义编排模式');
  }, [savedLayout, viewportProfile]);

  const saveAndExit = useCallback(() => {
    if (areDashboardLayoutsEqual(draftLayout, savedLayout)) {
      setIsEditing(false);
      setAnnouncement('已退出编排模式');
      return;
    }
    saveDashboardLayout(draftLayout);
    setSavedLayout(draftLayout);
    setIsEditing(false);
    setAnnouncement('已保存仪表盘布局配置');
    notify('success', '仪表盘布局已保存');
  }, [draftLayout, savedLayout]);

  const discardAndExit = useCallback(() => {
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
