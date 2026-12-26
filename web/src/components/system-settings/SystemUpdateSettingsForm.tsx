import { useId, useState } from 'react';
import type { UpdateConfig } from '../../types/config';
import { DisclosureButton } from '../ui/DisclosureButton';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { inputCls, selectCls } from '../ui/styles';
import { isSafeHttpUrl } from './systemSettingsHelpers';
import { clampCheckIntervalHours } from './systemUpdateHelpers';

interface SystemUpdateSettingsFormProps {
  updateCfg: UpdateConfig;
  restarting: boolean;
  applying?: boolean;
  onPatchUpdate: (patch: Partial<UpdateConfig>) => void;
}

function isUpdateChannel(value: string): value is UpdateConfig['channel'] {
  return value === 'auto' || value === 'stable' || value === 'dev';
}

export function SystemUpdateSettingsForm({
  updateCfg,
  restarting,
  applying = false,
  onPatchUpdate,
}: SystemUpdateSettingsFormProps) {
  const [showWatchtower, setShowWatchtower] = useState(() =>
    Boolean(updateCfg.watchtower_url?.trim())
  );
  const watchtowerPanelId = useId();
  const trimmedWatchtowerUrl = updateCfg.watchtower_url?.trim() || '';
  const watchtowerUrlError =
    trimmedWatchtowerUrl && !isSafeHttpUrl(trimmedWatchtowerUrl)
      ? 'Watchtower URL 必须是有效的 http:// 或 https:// URL'
      : undefined;

  return (
    <div className="space-y-1">
      <FormRow
        label="更新通道"
        tip="推荐选择「跟随当前部署通道」，避免面板切换测试版与宿主机 compose.yaml / Dockge 标签发生冲突"
      >
        <FieldSelect
          value={updateCfg.channel}
          disabled={restarting || applying}
          onChange={(e) => {
            if (isUpdateChannel(e.target.value)) {
              onPatchUpdate({ channel: e.target.value });
            }
          }}
          className={selectCls}
        >
          <option value="auto">跟随当前部署通道（推荐）</option>
          <option value="stable">稳定版 (stable / :latest)</option>
          <option value="dev">测试版 (dev / :dev)</option>
        </FieldSelect>
      </FormRow>

      <FormRow label="定时检测更新" group>
        <Switch
          checked={updateCfg.auto_check_enabled}
          onChange={(checked) => onPatchUpdate({ auto_check_enabled: checked })}
          label="开启后台定时检测新版本"
        />
      </FormRow>

      {updateCfg.auto_check_enabled && (
        <FormRow label="检测周期（小时）" extra="范围 1–168 小时，默认每 6 小时检测一次。">
          <FieldInput
            type="number"
            min={1}
            max={168}
            value={updateCfg.check_interval_hours}
            onChange={(e) =>
              onPatchUpdate({
                check_interval_hours: clampCheckIntervalHours(e.target.value),
              })
            }
            className={`${inputCls} max-w-[140px]`}
          />
        </FormRow>
      )}

      <FormRow label="新版本通知" group>
        <Switch
          checked={updateCfg.notify_on_new_version}
          onChange={(checked) => onPatchUpdate({ notify_on_new_version: checked })}
          label="发现新版本时通过已启用的通知渠道（Telegram / 企业微信等）提醒一次"
        />
      </FormRow>

      <FormRow
        label="空闲自动更新"
        extra="仅在当前无活跃同步/拉树/工作流任务且处于同通道无漂移状态时静默执行；绝不中断进行中的任务。"
        group
      >
        <Switch
          checked={updateCfg.auto_update_enabled}
          onChange={(checked) => onPatchUpdate({ auto_update_enabled: checked })}
          label="检测到同通道新版本后，在系统空闲时自动执行更新"
        />
      </FormRow>

      <div className="pt-2">
        <DisclosureButton
          expanded={showWatchtower}
          controlsId={watchtowerPanelId}
          onClick={() => setShowWatchtower((prev) => !prev)}
          className="text-xs font-medium text-ink-secondary hover:text-ink-primary underline-offset-4 hover:underline transition-colors"
        >
          {showWatchtower
            ? '收起可选 Watchtower HTTP API 配置'
            : '展开可选 Watchtower HTTP API 配置（不挂 docker.sock 时使用）'}
        </DisclosureButton>
      </div>

      {showWatchtower && (
        <div id={watchtowerPanelId} className="space-y-1 pt-2 border-t border-border-subtle">
          <FormRow
            label="Watchtower URL"
            extra="仅在不挂载 /var/run/docker.sock 时需要填写，例如 http://watchtower:8080/v1/update"
            error={watchtowerUrlError}
          >
            <FieldInput
              spellCheck={false}
              value={updateCfg.watchtower_url}
              onChange={(e) => onPatchUpdate({ watchtower_url: e.target.value })}
              placeholder="http://watchtower:8080/v1/update"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="Watchtower Token" extra="留空保持已保存的密钥不变">
            <FieldInput
              type="password"
              autoComplete="off"
              spellCheck={false}
              value={updateCfg.watchtower_token}
              onChange={(e) =>
                onPatchUpdate({ watchtower_token: e.target.value, clear_watchtower_token: false })
              }
              placeholder="留空则保持原 Token 不变"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
        </div>
      )}
    </div>
  );
}
