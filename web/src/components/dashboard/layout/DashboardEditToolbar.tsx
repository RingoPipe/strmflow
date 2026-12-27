import { useState } from 'react';
import {
  Check,
  Download,
  Eraser,
  Monitor,
  SlidersHorizontal,
  Smartphone,
  Sparkles,
} from 'lucide-react';
import { notify } from '../../../stores/toastStore';
import type {
  DashboardDeviceProfile,
  DashboardLayoutConfig,
  DashboardPresetId,
} from '../../../types/dashboardLayout';
import { CopyButton } from '../../ui/CopyButton';
import { Modal } from '../../ui/Modal';
import { SegmentedControl } from '../../ui/SegmentedControl';
import {
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  selectCompactCls,
  textareaCls,
} from '../../ui/styles';
import { DASHBOARD_PRESET_LIST } from './layoutPresets';
import { parseDashboardLayoutJson } from './layoutStorage';

export interface DashboardEditToolbarProps {
  isEditing: boolean;
  activeProfile: DashboardDeviceProfile;
  isDirty: boolean;
  onEnterEdit: () => void;
  onSaveAndExit: () => void;
  onChangeProfile: (profile: DashboardDeviceProfile) => void;
  onApplyPreset: (presetId: DashboardPresetId) => void;
  onSyncMobileFromDesktop: () => void;
  onClearActiveProfile: () => void;
  onImportLayout: (layout: DashboardLayoutConfig) => void;
  getExportJson: () => string;
}

export function DashboardEditToolbar({
  isEditing,
  activeProfile,
  isDirty,
  onEnterEdit,
  onSaveAndExit,
  onChangeProfile,
  onApplyPreset,
  onSyncMobileFromDesktop,
  onClearActiveProfile,
  onImportLayout,
  getExportJson,
}: DashboardEditToolbarProps) {
  const [ioModalOpen, setIoModalOpen] = useState(false);
  const [jsonText, setJsonText] = useState('');
  const [importError, setImportError] = useState('');
  const [selectedPreset, setSelectedPreset] = useState<string>('');

  const openIoModal = () => {
    setJsonText(getExportJson());
    setImportError('');
    setIoModalOpen(true);
  };

  const handleImportSubmit = () => {
    const parsed = parseDashboardLayoutJson(jsonText);
    if (!parsed.ok) {
      setImportError(parsed.error);
      return;
    }
    onImportLayout(parsed.layout);
    setImportError('');
    setIoModalOpen(false);
    notify('success', '布局 JSON 已加载到草稿，点击保存后生效');
  };

  if (!isEditing) {
    return (
      <button type="button" onClick={onEnterEdit} className={btnSecondaryCls}>
        <SlidersHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
        <span>自定义布局</span>
      </button>
    );
  }

  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <SegmentedControl
          size="xs"
          ariaLabel="选择正在编排的终端视图"
          value={activeProfile}
          onChange={onChangeProfile}
          options={[
            {
              value: 'desktop',
              label: (
                <span className="inline-flex items-center gap-1">
                  <Monitor className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>桌面端</span>
                </span>
              ),
            },
            {
              value: 'mobile',
              label: (
                <span className="inline-flex items-center gap-1">
                  <Smartphone className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>手机端</span>
                </span>
              ),
            },
          ]}
        />

        <select
          aria-label="套用布局预设"
          value={selectedPreset}
          onChange={(e) => {
            const val = e.target.value as DashboardPresetId | '';
            if (val) {
              onApplyPreset(val);
              setSelectedPreset('');
            }
          }}
          className={selectCompactCls}
        >
          <option value="">套用预设…</option>
          {DASHBOARD_PRESET_LIST.map((preset) => (
            <option key={preset.id} value={preset.id}>
              {preset.label}
            </option>
          ))}
        </select>

        <button type="button" onClick={onSyncMobileFromDesktop} className={btnGhostCls}>
          <Sparkles className="h-3.5 w-3.5" aria-hidden="true" />
          <span>同步到手机端</span>
        </button>

        <button type="button" onClick={openIoModal} className={btnGhostCls}>
          <Download className="h-3.5 w-3.5" aria-hidden="true" />
          <span>导入/导出</span>
        </button>

        <button type="button" onClick={onClearActiveProfile} className={btnDangerCls}>
          <Eraser className="h-3.5 w-3.5" aria-hidden="true" />
          <span>清空画布</span>
        </button>

        <button type="button" onClick={onSaveAndExit} className={btnPrimaryCls}>
          <Check className="h-3.5 w-3.5" aria-hidden="true" />
          <span>{isDirty ? '保存布局' : '完成编排'}</span>
        </button>
      </div>

      <Modal
        open={ioModalOpen}
        title="导入或导出仪表盘布局"
        subtitle="包含桌面端与手机端两套独立编排配置，便于跨设备迁移与备份"
        widthCls="max-w-xl"
        onClose={() => setIoModalOpen(false)}
        error={importError || undefined}
        footer={({ requestClose }) => (
          <>
            <CopyButton text={jsonText} label="复制 JSON" />
            <button type="button" onClick={requestClose} className={btnSecondaryCls}>
              取消
            </button>
            <button type="button" onClick={handleImportSubmit} className={btnPrimaryCls}>
              应用导入配置
            </button>
          </>
        )}
      >
        <div className="space-y-2">
          <label
            htmlFor="dashboard-layout-json-input"
            className="block text-xs font-medium text-ink-secondary"
          >
            布局配置 JSON
          </label>
          <textarea
            id="dashboard-layout-json-input"
            rows={12}
            value={jsonText}
            onChange={(e) => {
              setJsonText(e.target.value);
              if (importError) setImportError('');
            }}
            className={`${textareaCls} font-mono text-xs`}
          />
        </div>
      </Modal>
    </>
  );
}
