import { Copy, RefreshCw } from 'lucide-react';
import type { CloudStatusRule } from '../../../types/config';
import type { DriveRecord } from '../../../types/drives';
import type { SyncTask } from '../../../types/tasks';
import type { WorkflowNode } from '../../../types/workflows';
import { FieldInput, FieldSelect, FormField } from '../../ui/FormControls';
import { IconButton } from '../../ui/IconButton';
import { btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { CRON_PRESETS } from './inspectorHelpers';

const INSPECTOR_LABEL_CLS = 'block text-[11px] font-medium text-ink-muted mb-1';

const EVENT_FILTER_KEYS = [
  'drive_id',
  'task_id',
  'account_id',
  'pool_id',
  'mount_rule_id',
] as const;

type EventFilterKey = (typeof EVENT_FILTER_KEYS)[number];

function allowedEventFilterKeys(eventType: string): readonly EventFilterKey[] {
  switch (eventType) {
    case 'pool_degraded':
      return ['account_id', 'pool_id'];
    case 'mount_dropped':
      return ['mount_rule_id'];
    case 'watch_renewal_failed':
      return ['drive_id'];
    default:
      return ['drive_id', 'task_id'];
  }
}

function buildEventTypePatch(
  currentConfig: WorkflowNode['config'],
  nextEventType: string
): Record<string, unknown> {
  const allowed = new Set<EventFilterKey>(allowedEventFilterKeys(nextEventType));
  const patch: Record<string, unknown> = { event_type: nextEventType };
  for (const key of EVENT_FILTER_KEYS) {
    if (!allowed.has(key) && currentConfig[key]) {
      patch[key] = '';
    }
  }
  return patch;
}

interface TriggerConfigEditorProps {
  selectedNode: WorkflowNode;
  drives: DriveRecord[];
  tasks: SyncTask[];
  mountChecks?: CloudStatusRule[];
  webhookUrl: string;
  visibleWebhookToken: string;
  rotatingToken: boolean;
  onUpdateConfig: (patch: Record<string, unknown>) => void;
  onCopyWebhook: () => void;
  onRotateWebhookToken: () => void;
}

export function TriggerConfigEditor({
  selectedNode,
  drives,
  tasks,
  mountChecks = [],
  webhookUrl,
  visibleWebhookToken,
  rotatingToken,
  onUpdateConfig,
  onCopyWebhook,
  onRotateWebhookToken,
}: TriggerConfigEditorProps) {
  switch (selectedNode.kind) {
    case 'trigger_cron':
      return (
        <div className="space-y-2">
          <FormField
            label="5 段 Cron 表达式（分 时 日 月 周，本地时区）"
            labelClassName={INSPECTOR_LABEL_CLS}
          >
            <FieldInput
              value={selectedNode.config.cron || ''}
              onChange={(e) => onUpdateConfig({ cron: e.target.value })}
              placeholder="0 3 * * *"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormField>
          <div className="flex flex-wrap gap-1">
            {CRON_PRESETS.map((p) => (
              <button
                key={p.val}
                type="button"
                onClick={() => onUpdateConfig({ cron: p.val })}
                className="inline-flex items-center min-h-6 rounded border border-border-default px-2 py-0.5 text-[10px] text-ink-secondary hover:border-border-strong hover:text-ink-primary"
              >
                {p.label}
              </button>
            ))}
          </div>
        </div>
      );

    case 'trigger_webhook':
      return (
        <div className="space-y-2">
          <FormField
            label="专属触发接口（无需登录 Cookie，凭 token 鉴权）"
            labelClassName="block text-[11px] font-medium text-ink-muted mb-2"
            extra={
              <>
                {visibleWebhookToken
                  ? '当前密钥仅展示一次，请及时复制保存。'
                  : '已有密钥已隐藏，留空保存不会清除；点击右侧按钮可重置生成新密钥。'}{' '}
                支持 POST JSON 请求体，下游条件节点和通知模板可通过 <code>{'{{payload}}'}</code>{' '}
                引用；加 <code>&amp;async=true</code> 可异步立即返回。
              </>
            }
            extraClassName="mt-2 text-[11px] text-ink-muted"
          >
            <div className="flex items-center gap-1.5">
              <FieldInput
                readOnly
                value={webhookUrl}
                className={`${inputCls} font-mono text-[11px] bg-surface-subtle`}
              />
              {visibleWebhookToken && (
                <IconButton
                  label="复制触发地址"
                  onClick={onCopyWebhook}
                  className={`${btnSecondaryCls} px-2.5`}
                >
                  <Copy className="h-3.5 w-3.5" aria-hidden="true" />
                </IconButton>
              )}
              <IconButton
                label="重置 Webhook 密钥"
                disabled={rotatingToken}
                onClick={onRotateWebhookToken}
                className={`${btnSecondaryCls} px-2.5`}
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${rotatingToken ? 'animate-spin' : ''}`}
                  aria-hidden="true"
                />
              </IconButton>
            </div>
          </FormField>
        </div>
      );

    case 'trigger_event': {
      const eventType = selectedNode.config.event_type || 'drive_push_completed';
      return (
        <div className="space-y-2.5">
          <FormField label="监听内部事件" labelClassName={INSPECTOR_LABEL_CLS}>
            <FieldSelect
              value={eventType}
              onChange={(e) =>
                onUpdateConfig(buildEventTypePatch(selectedNode.config, e.target.value))
              }
              className={selectCls}
            >
              <option value="drive_push_completed">网盘 Push / 增量同步完成</option>
              <option value="task_completed">指定同步任务完成</option>
              <option value="circuit_breaker_triggered">防炸库熔断告警触发</option>
              <option value="pool_degraded">Google 账号池降级 / 异常</option>
              <option value="watch_renewal_failed">Push Watch 通道续期失败</option>
              <option value="mount_dropped">云盘挂载点掉盘</option>
            </FieldSelect>
          </FormField>
          {eventType === 'pool_degraded' ? (
            <>
              <FormField label="限定账号 ID（留空不限）" labelClassName={INSPECTOR_LABEL_CLS}>
                <FieldInput
                  value={selectedNode.config.account_id || ''}
                  onChange={(e) => onUpdateConfig({ account_id: e.target.value })}
                  placeholder="留空匹配任意账号"
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormField>
              <FormField label="限定账号池 ID（留空不限）" labelClassName={INSPECTOR_LABEL_CLS}>
                <FieldInput
                  value={selectedNode.config.pool_id || ''}
                  onChange={(e) => onUpdateConfig({ pool_id: e.target.value })}
                  placeholder="留空匹配任意账号池"
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormField>
            </>
          ) : eventType === 'mount_dropped' ? (
            <FormField label="限定掉盘检测规则（留空不限）" labelClassName={INSPECTOR_LABEL_CLS}>
              {mountChecks.length > 0 ? (
                <FieldSelect
                  value={selectedNode.config.mount_rule_id || ''}
                  onChange={(e) => onUpdateConfig({ mount_rule_id: e.target.value })}
                  className={selectCls}
                >
                  <option value="">任意掉盘检测规则</option>
                  {mountChecks.map((rule) => (
                    <option key={rule.id} value={rule.id}>
                      {rule.name}
                    </option>
                  ))}
                </FieldSelect>
              ) : (
                <FieldInput
                  value={selectedNode.config.mount_rule_id || ''}
                  onChange={(e) => onUpdateConfig({ mount_rule_id: e.target.value })}
                  placeholder="留空匹配任意规则"
                  className={`${inputCls} font-mono text-xs`}
                />
              )}
            </FormField>
          ) : (
            <>
              <FormField label="限定网盘（留空不限）" labelClassName={INSPECTOR_LABEL_CLS}>
                <FieldSelect
                  value={selectedNode.config.drive_id || ''}
                  onChange={(e) => onUpdateConfig({ drive_id: e.target.value })}
                  className={selectCls}
                >
                  <option value="">任意网盘</option>
                  {drives.map((d) => (
                    <option key={d.drive_id} value={d.drive_id}>
                      {d.drive_name}
                    </option>
                  ))}
                </FieldSelect>
              </FormField>
              {eventType !== 'watch_renewal_failed' && (
                <FormField label="限定同步任务（留空不限）" labelClassName={INSPECTOR_LABEL_CLS}>
                  <FieldSelect
                    value={selectedNode.config.task_id || ''}
                    onChange={(e) => onUpdateConfig({ task_id: e.target.value })}
                    className={selectCls}
                  >
                    <option value="">任意任务</option>
                    {tasks.map((t) => (
                      <option key={t.id} value={t.id}>
                        {t.name}
                      </option>
                    ))}
                  </FieldSelect>
                </FormField>
              )}
            </>
          )}
        </div>
      );
    }

    default:
      return null;
  }
}
