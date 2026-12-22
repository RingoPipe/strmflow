import { useCallback, useEffect, useId, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowUpCircle,
  CheckCircle2,
  Copy,
  ExternalLink,
  RefreshCw,
  ShieldCheck,
} from 'lucide-react';
import { authApi } from '../../api/auth';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import type { AppConfig, UpdateCapability, UpdateConfig, UpdateStatusSnapshot } from '../../types';
import { copyToClipboard } from '../../utils/clipboard';
import { getErrorMessage } from '../../utils/error';
import { AlertBanner } from '../ui/AlertBanner';
import { DisclosureButton } from '../ui/DisclosureButton';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { MetaTag } from '../ui/PrecisionPrimitives';
import { ScrollableRegion } from '../ui/ScrollableRegion';
import { btnSecondaryCls, btnPrimaryCls, inputCls, selectCls } from '../ui/styles';
import { ReleaseNotesMarkdown } from './ReleaseNotesMarkdown';
import { DEFAULT_UPDATE_CONFIG, type SettingsNotifyFn } from './systemSettingsTypes';

interface SystemUpdateSectionProps {
  draft: AppConfig;
  onChange: (next: AppConfig) => void;
  notify: SettingsNotifyFn;
}

const CAPABILITY_LABEL: Record<UpdateCapability, string> = {
  docker_socket: 'Docker Socket 热切换就绪（支持失败自动回滚）',
  watchtower_api: 'Watchtower API 更新就绪',
  docker_manual: 'Docker 仅检测提醒（未挂载 docker.sock）',
  native_binary: '裸机二进制自更新就绪（SHA-256 校验）',
};

export function SystemUpdateSection({ draft, onChange, notify }: SystemUpdateSectionProps) {
  const updateCfg = draft.update || DEFAULT_UPDATE_CONFIG;
  const [status, setStatus] = useState<UpdateStatusSnapshot | null>(null);
  const { loading, run: runLoadStatus } = useAbortableRequest({ initialLoading: true });
  const [checking, setChecking] = useState(false);
  const [applying, setApplying] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [confirmDrift, setConfirmDrift] = useState(false);
  const [showWatchtower, setShowWatchtower] = useState(() =>
    Boolean(updateCfg.watchtower_url?.trim())
  );
  const watchtowerPanelId = useId();
  const pollTimerRef = useRef<number | null>(null);
  const pollAbortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);

  const patchUpdate = (patch: Partial<UpdateConfig>) => {
    onChange({
      ...draft,
      update: { ...updateCfg, ...patch },
    });
  };

  const stopRestartPolling = useCallback(() => {
    if (pollTimerRef.current !== null) {
      window.clearTimeout(pollTimerRef.current);
      pollTimerRef.current = null;
    }
    if (pollAbortRef.current) {
      pollAbortRef.current.abort();
      pollAbortRef.current = null;
    }
  }, []);

  const loadStatus = useCallback(
    async (channelOverride?: string) => {
      await runLoadStatus(
        (signal) => authApi.getUpdateStatus({ channel: channelOverride, signal }),
        {
          onSuccess: (snap) => setStatus(snap),
          onError: (err) => notify('error', getErrorMessage(err)),
        }
      );
    },
    [notify, runLoadStatus]
  );

  useEffect(() => {
    void loadStatus(updateCfg.channel);
  }, [loadStatus, updateCfg.channel]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      stopRestartPolling();
      setRestarting(false);
    };
  }, [stopRestartPolling]);

  const startRestartPolling = useCallback(
    (initialBootId: string | null) => {
      stopRestartPolling();
      setRestarting(true);
      let attempts = 0;
      let sawOffline = false;
      let baselineBootId = initialBootId?.trim() || null;

      const pollOnce = async () => {
        pollTimerRef.current = null;
        if (!mountedRef.current) return;
        attempts += 1;
        const ctrl = new AbortController();
        pollAbortRef.current = ctrl;
        try {
          const resp = await fetch('/healthz', { cache: 'no-store', signal: ctrl.signal });
          if (!mountedRef.current || ctrl.signal.aborted) return;
          if (!resp.ok) {
            sawOffline = true;
          } else {
            let bootId: string | null = null;
            try {
              const data = (await resp.json()) as { boot_id?: unknown };
              if (typeof data?.boot_id === 'string' && data.boot_id.trim()) {
                bootId = data.boot_id.trim();
              }
            } catch {
              // Fall back to /readyz check after an offline transition if /healthz is non-JSON.
            }
            if (!mountedRef.current || ctrl.signal.aborted) return;

            if (baselineBootId && bootId) {
              if (bootId !== baselineBootId) {
                stopRestartPolling();
                window.location.reload();
                return;
              }
            } else if (!baselineBootId && !sawOffline && bootId) {
              baselineBootId = bootId;
            } else if (sawOffline) {
              const readyResp = await fetch('/readyz', {
                cache: 'no-store',
                signal: ctrl.signal,
              });
              if (!mountedRef.current || ctrl.signal.aborted) return;
              if (readyResp.ok) {
                stopRestartPolling();
                window.location.reload();
                return;
              }
            }
          }
        } catch {
          if (!mountedRef.current || ctrl.signal.aborted) return;
          sawOffline = true;
        } finally {
          if (pollAbortRef.current === ctrl) {
            pollAbortRef.current = null;
          }
        }

        if (!mountedRef.current) return;
        if (attempts >= 45) {
          stopRestartPolling();
          setRestarting(false);
          notify('info', '等待重启超时，请手动刷新页面确认新版本状态');
          return;
        }
        pollTimerRef.current = window.setTimeout(() => {
          void pollOnce();
        }, 2000);
      };

      pollTimerRef.current = window.setTimeout(() => {
        void pollOnce();
      }, 2000);
    },
    [notify, stopRestartPolling]
  );

  const handleCheck = async () => {
    setChecking(true);
    setConfirmDrift(false);
    try {
      const snap = await authApi.checkUpdate(updateCfg.channel);
      setStatus(snap);
      if (snap.latest?.has_update) {
        notify('info', `发现新版本 ${snap.latest.latest_version}`);
      } else {
        notify('success', `当前已是最新版本（v${snap.current_version}）`);
      }
    } catch (err: unknown) {
      notify('error', getErrorMessage(err));
    } finally {
      setChecking(false);
    }
  };

  const handleApply = async (allowDrift: boolean) => {
    if (status?.compose_drift_warning && !allowDrift) {
      setConfirmDrift(true);
      return;
    }
    setApplying(true);
    setConfirmDrift(false);
    try {
      const res = await authApi.applyUpdate({
        channel: updateCfg.channel,
        allow_channel_switch: allowDrift,
      });
      notify(res.started ? 'success' : 'info', res.message);
      if (res.will_restart) {
        startRestartPolling(status?.boot_id ?? null);
      } else {
        await loadStatus(updateCfg.channel);
      }
    } catch (err: unknown) {
      notify('error', getErrorMessage(err));
    } finally {
      setApplying(false);
    }
  };

  const handleCopyCommand = async () => {
    if (!status?.manual_command) return;
    const copied = await copyToClipboard(status.manual_command);
    if (copied) {
      notify('success', '更新命令已复制到剪贴板');
    } else {
      notify('error', '复制失败，请手动选中复制');
    }
  };

  const latest = status?.latest;
  const hasUpdate = Boolean(latest?.has_update);

  return (
    <div className="space-y-5 max-w-2xl">
      <div className="rounded-lg border border-border-subtle bg-surface-subtle/50 p-4 space-y-3">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-sm font-semibold text-ink-primary">
                当前版本 v{status?.current_version ?? '0.2.1'}
              </span>
              {status?.current_commit && status.current_commit !== 'unknown' && (
                <MetaTag>{status.current_commit.slice(0, 7)}</MetaTag>
              )}
              <MetaTag>运行通道: {status?.current_channel ?? 'stable'}</MetaTag>
            </div>
            <div className="flex items-center gap-1.5 text-xs text-ink-muted">
              <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
              <span>
                {loading && !status
                  ? '正在探测当前部署模式...'
                  : status
                    ? CAPABILITY_LABEL[status.capability]
                    : '未能获取更新能力状态'}
              </span>
            </div>
            {status?.container_image && (
              <div className="text-[11px] font-mono text-ink-muted break-all">
                当前镜像：{status.container_image}
                {status.target_image && status.target_image !== status.container_image
                  ? ` -> 目标镜像：${status.target_image}`
                  : ''}
              </div>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={checking || applying || restarting}
              onClick={handleCheck}
              className={btnSecondaryCls}
            >
              <RefreshCw className={`h-3.5 w-3.5 ${checking ? 'animate-spin' : ''}`} />
              {checking ? '检查中...' : '立即检查更新'}
            </button>
            {status?.can_self_update && (hasUpdate || Boolean(status.compose_drift_warning)) && (
              <button
                type="button"
                disabled={applying || restarting || checking}
                onClick={() => handleApply(false)}
                className={btnPrimaryCls}
              >
                <ArrowUpCircle className="h-3.5 w-3.5" />
                {restarting
                  ? '正在重启恢复...'
                  : applying
                    ? '更新执行中...'
                    : `立即更新${latest ? ` (${latest.latest_version})` : ''}`}
              </button>
            )}
          </div>
        </div>

        <div className="!mt-0">
          <div role="status" aria-live="polite">
            {restarting && (
              <div className="mt-3 rounded-md border border-border-default bg-surface-card px-3 py-2 text-xs text-ink-primary">
                更新已下发，服务正在重启切换中，恢复健康后页面将自动刷新...
              </div>
            )}
          </div>

          <div
            className={
              status?.compose_drift_warning
                ? 'mt-3 rounded-md border border-border-warning bg-surface-warning/80 px-3 py-2.5 text-xs text-ink-warning space-y-2'
                : undefined
            }
          >
            <div role="status" aria-live="polite">
              {status?.compose_drift_warning && (
                <div className="flex items-start gap-2">
                  <AlertTriangle
                    aria-hidden="true"
                    className="h-4 w-4 shrink-0 mt-0.5 text-amber-600 dark:text-amber-400"
                  />
                  <span>{status.compose_drift_warning}</span>
                </div>
              )}
            </div>
            {status?.compose_drift_warning && confirmDrift && (
              <div className="flex items-center justify-end gap-2 pt-1">
                <button
                  type="button"
                  onClick={() => setConfirmDrift(false)}
                  className={btnSecondaryCls}
                >
                  取消
                </button>
                <button
                  type="button"
                  disabled={applying}
                  onClick={() => handleApply(true)}
                  className={btnPrimaryCls}
                >
                  我已知晓，确认跨通道更新
                </button>
              </div>
            )}
          </div>

          <div role="status" aria-live="polite">
            {status?.pinned_tag_warning && (
              <div className="mt-3 rounded-md border border-border-warning/80 bg-surface-warning/60 px-3 py-2 text-xs text-ink-warning">
                {status.pinned_tag_warning}
              </div>
            )}
          </div>
        </div>

        {latest && (
          <div className="pt-3 border-t border-border-subtle space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
              <div className="flex items-center gap-1.5 font-medium text-ink-primary">
                {latest.has_update ? (
                  <ArrowUpCircle className="h-3.5 w-3.5 text-ink-primary" />
                ) : (
                  <CheckCircle2 className="h-3.5 w-3.5 text-ink-success" />
                )}
                <span>
                  {latest.has_update
                    ? `发现新版本：${latest.latest_version}（${latest.channel}）`
                    : `已是最新：${latest.latest_version}（${latest.channel}）`}
                </span>
              </div>
              {latest.release_url && (
                <a
                  href={latest.release_url}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1 text-ink-secondary hover:text-ink-primary hover:underline"
                >
                  查看发布页 <ExternalLink className="h-3 w-3" />
                </a>
              )}
            </div>
            {latest.release_notes && <ReleaseNotesMarkdown markdown={latest.release_notes} />}
          </div>
        )}

        {status?.capability === 'docker_manual' && status.manual_command && (
          <div className="pt-3 border-t border-border-subtle space-y-2">
            <div className="flex items-center justify-between gap-2 text-xs text-ink-secondary">
              <span>
                宿主机一键升级命令（或在 compose.yaml 挂载 /var/run/docker.sock 开启面板直更）：
              </span>
              <button type="button" onClick={handleCopyCommand} className={btnSecondaryCls}>
                <Copy className="h-3 w-3" /> 复制命令
              </button>
            </div>
            <ScrollableRegion
              as="code"
              label="宿主机一键升级命令"
              className="block rounded-md border border-border-subtle bg-surface-card text-ink-primary px-3 py-2 text-[11px] font-mono overflow-x-auto"
            >
              {status.manual_command}
            </ScrollableRegion>
          </div>
        )}

        {status?.last_error && (
          <AlertBanner variant="danger" compact>
            最近一次检查/更新异常：{status.last_error}
          </AlertBanner>
        )}
      </div>

      <div className="space-y-1">
        <FormRow
          label="更新通道"
          tip="推荐选择「跟随当前部署通道」，避免面板切换测试版与宿主机 compose.yaml / Dockge 标签发生冲突"
        >
          <FieldSelect
            value={updateCfg.channel}
            disabled={restarting}
            onChange={(e) => patchUpdate({ channel: e.target.value as UpdateConfig['channel'] })}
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
            onChange={(checked) => patchUpdate({ auto_check_enabled: checked })}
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
                patchUpdate({
                  check_interval_hours: Math.max(1, Math.min(168, Number(e.target.value) || 6)),
                })
              }
              className={`${inputCls} max-w-[140px]`}
            />
          </FormRow>
        )}

        <FormRow label="新版本通知" group>
          <Switch
            checked={updateCfg.notify_on_new_version}
            onChange={(checked) => patchUpdate({ notify_on_new_version: checked })}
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
            onChange={(checked) => patchUpdate({ auto_update_enabled: checked })}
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
            >
              <FieldInput
                value={updateCfg.watchtower_url}
                onChange={(e) => patchUpdate({ watchtower_url: e.target.value })}
                placeholder="http://watchtower:8080/v1/update"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="Watchtower Token" extra="留空保持已保存的密钥不变">
              <FieldInput
                type="password"
                value={updateCfg.watchtower_token}
                onChange={(e) =>
                  patchUpdate({ watchtower_token: e.target.value, clear_watchtower_token: false })
                }
                placeholder="留空则保持原 Token 不变"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
          </div>
        )}
      </div>
    </div>
  );
}
