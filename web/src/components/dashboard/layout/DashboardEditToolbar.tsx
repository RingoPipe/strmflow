import { useLayoutEffect, useRef, useState } from 'react';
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
import { btnPrimaryCls, btnSecondaryCls, textareaCls } from '../../ui/styles';
import { DASHBOARD_PRESET_LIST } from './layoutPresets';
import { parseDashboardLayoutJson } from './layoutStorage';

export interface DashboardEditToolbarProps {
  isEditing: boolean;
  saving?: boolean;
  activeProfile: DashboardDeviceProfile;
  isDirty: boolean;
  onEnterEdit: () => void;
  onSaveAndExit: () => void | Promise<void>;
  onChangeProfile: (profile: DashboardDeviceProfile) => void;
  onApplyPreset: (presetId: DashboardPresetId) => void;
  onSyncMobileFromDesktop: () => void;
  onClearActiveProfile: () => void;
  onImportLayout: (layout: DashboardLayoutConfig) => void;
  getExportJson: () => string;
}

const TOOLBAR_CONTROL_BASE =
  'inline-flex items-center justify-center gap-1.5 h-8 max-lg:h-11 rounded-lg text-xs leading-none font-medium transition-[color,background-color,border-color,transform] duration-150 shrink-0 disabled:opacity-50 disabled:cursor-not-allowed';

const TOOLBAR_GHOST_BTN = `${TOOLBAR_CONTROL_BASE} border border-control-border bg-surface-card hover:bg-surface-subtle hover:border-control-border-hover text-ink-secondary hover:text-ink-primary active:scale-[0.98] px-2.5`;

const TOOLBAR_DANGER_BTN = `${TOOLBAR_CONTROL_BASE} border border-border-danger bg-surface-danger hover:bg-surface-danger-hover text-ink-danger focus-visible:outline-focus-ring-danger active:scale-[0.98] px-2.5`;

const TOOLBAR_PRIMARY_BTN = `${TOOLBAR_CONTROL_BASE} border sf-btn-primary active:scale-[0.98] px-3`;

const TOOLBAR_SELECT_CLS =
  'h-8 max-lg:h-11 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 text-xs max-lg:text-base leading-none text-ink-primary focus:border-ink-success focus:ring-2 focus:ring-emerald-500/15 transition-[border-color,box-shadow,background-color] duration-150 shrink-0 disabled:opacity-50 disabled:cursor-not-allowed';

export function DashboardEditToolbar({
  isEditing,
  saving = false,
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
  const profileBtnRefs = useRef<Partial<Record<DashboardDeviceProfile, HTMLButtonElement | null>>>(
    {}
  );
  const [profileIndicator, setProfileIndicator] = useState<{ left: number; width: number } | null>(
    null
  );

  useLayoutEffect(() => {
    if (!isEditing) return;
    const activeBtn = profileBtnRefs.current[activeProfile];
    if (!activeBtn) return;
    const nextLeft = activeBtn.offsetLeft;
    const nextWidth = activeBtn.offsetWidth;
    if (nextWidth > 0) {
      setProfileIndicator((prev) =>
        prev && prev.left === nextLeft && prev.width === nextWidth
          ? prev
          : { left: nextLeft, width: nextWidth }
      );
    }
  }, [activeProfile, isEditing]);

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
        <SlidersHorizontal className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        <span>自定义布局</span>
      </button>
    );
  }

  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <div
          role="group"
          aria-label="选择正在编排的终端视图"
          className="relative inline-flex items-center h-8 max-lg:h-11 rounded-lg border border-border-default bg-surface-subtle p-[3px] shrink-0"
        >
          {profileIndicator && (
            <span
              aria-hidden="true"
              style={{
                width: `${profileIndicator.width}px`,
                transform: `translate3d(${profileIndicator.left}px, 0, 0)`,
              }}
              className="pointer-events-none absolute top-[3px] bottom-[3px] left-0 rounded-[5px] bg-surface-card dark:bg-surface-elevated shadow-card transition-[transform,width] duration-200 ease-[var(--ease-spring)]"
            />
          )}
          {(
            [
              { value: 'desktop', label: '桌面端', Icon: Monitor },
              { value: 'mobile', label: '手机端', Icon: Smartphone },
            ] as const
          ).map(({ value, label, Icon }) => {
            const active = activeProfile === value;
            return (
              <button
                key={value}
                ref={(el) => {
                  profileBtnRefs.current[value] = el;
                }}
                type="button"
                disabled={saving}
                aria-pressed={active}
                onClick={() => onChangeProfile(value)}
                className={`relative z-10 inline-flex items-center justify-center gap-1.5 h-full rounded-[5px] px-2.5 text-xs leading-none font-medium whitespace-nowrap transition-colors duration-150 disabled:opacity-50 disabled:cursor-not-allowed ${
                  active
                    ? profileIndicator
                      ? 'text-ink-primary'
                      : 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                    : 'text-ink-secondary hover:text-ink-primary'
                }`}
              >
                <Icon className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                <span>{label}</span>
              </button>
            );
          })}
        </div>

        <select
          aria-label="套用布局预设"
          disabled={saving}
          value={selectedPreset}
          onChange={(e) => {
            const val = e.target.value as DashboardPresetId | '';
            if (val) {
              onApplyPreset(val);
              setSelectedPreset('');
            }
          }}
          className={TOOLBAR_SELECT_CLS}
        >
          <option value="">套用预设…</option>
          {DASHBOARD_PRESET_LIST.map((preset) => (
            <option key={preset.id} value={preset.id}>
              {preset.label}
            </option>
          ))}
        </select>

        <button
          type="button"
          disabled={saving}
          onClick={onSyncMobileFromDesktop}
          className={TOOLBAR_GHOST_BTN}
        >
          <Sparkles className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>同步到手机端</span>
        </button>

        <button type="button" disabled={saving} onClick={openIoModal} className={TOOLBAR_GHOST_BTN}>
          <Download className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>导入/导出</span>
        </button>

        <button
          type="button"
          disabled={saving}
          onClick={onClearActiveProfile}
          className={TOOLBAR_DANGER_BTN}
        >
          <Eraser className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>清空画布</span>
        </button>

        <button
          type="button"
          disabled={saving}
          aria-busy={saving || undefined}
          onClick={() => void onSaveAndExit()}
          className={TOOLBAR_PRIMARY_BTN}
        >
          <Check className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{saving ? '保存中...' : isDirty ? '保存布局' : '完成编排'}</span>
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
