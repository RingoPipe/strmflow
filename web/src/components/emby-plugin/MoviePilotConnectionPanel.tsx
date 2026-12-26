import { useEffect, useState } from 'react';
import { Download, Loader2, PlugZap } from 'lucide-react';
import type { MoviePilotConfig } from '../../types/config';
import { FieldInput, FormRow, Switch } from '../ui/FormControls';
import { Panel } from '../ui/Layout';
import { btnDangerToolbarCls, btnSecondaryCls, inputCls } from '../ui/styles';
import { isValidHttpUrl } from './embyPluginHelpers';
import { parseTimeoutDraft, resolveTimeoutOnBlur } from './moviePilotHelpers';

interface MoviePilotConnectionPanelProps {
  mpCfg: MoviePilotConfig;
  testingMp: boolean;
  syncingMp: boolean;
  onChangeMpCfg: (next: MoviePilotConfig) => void;
  onTestConnection: () => void;
  onSyncTemplates: () => void;
}

export function MoviePilotConnectionPanel({
  mpCfg,
  testingMp,
  syncingMp,
  onChangeMpCfg,
  onTestConnection,
  onSyncTemplates,
}: MoviePilotConnectionPanelProps) {
  const [timeoutText, setTimeoutText] = useState(() => String(mpCfg.timeout_seconds));
  const hostError =
    mpCfg.host.trim() && !isValidHttpUrl(mpCfg.host)
      ? '请填写有效的 http:// 或 https:// 地址'
      : undefined;
  const timeoutInvalid = parseTimeoutDraft(timeoutText) === null;

  useEffect(() => {
    setTimeoutText(String(mpCfg.timeout_seconds));
  }, [mpCfg.timeout_seconds]);

  return (
    <Panel title="连接 MoviePilot / NEO（可选弱依赖）">
      <div className="max-w-2xl space-y-1">
        <FormRow label="启用 MP 联动" tip="完全可选，关闭或离线时不影响本地模板反解与通知推送">
          <div className="pt-1">
            <Switch
              checked={mpCfg.enabled}
              onChange={(v) => onChangeMpCfg({ ...mpCfg, enabled: v })}
            />
          </div>
        </FormRow>

        <FormRow
          label="服务地址"
          error={hostError}
          tip="支持 MoviePilot v2 与 NEO，填写内网或反代地址"
        >
          <FieldInput
            value={mpCfg.host}
            onChange={(e) => onChangeMpCfg({ ...mpCfg, host: e.target.value })}
            placeholder="http://127.0.0.1:3000"
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>

        <FormRow
          label="API Key"
          tip="对应 MoviePilot 的 API_TOKEN（使用 X-API-KEY 请求头鉴权）"
          extra={
            mpCfg.clear_api_key
              ? '已标记为保存时清空已存密钥，重新输入新密钥可取消。'
              : '已保存的密钥不会回显，留空保存将保留原密钥。'
          }
        >
          <div className="flex flex-wrap gap-2">
            <FieldInput
              type="password"
              value={mpCfg.api_key}
              onChange={(e) =>
                onChangeMpCfg({
                  ...mpCfg,
                  api_key: e.target.value,
                  clear_api_key: false,
                })
              }
              placeholder="输入 API_TOKEN（留空保留已存密钥）"
              className={`${inputCls} font-mono text-xs flex-1 min-w-0 sm:min-w-[200px]`}
            />
            <button
              type="button"
              aria-pressed={Boolean(mpCfg.clear_api_key)}
              onClick={() =>
                onChangeMpCfg({
                  ...mpCfg,
                  api_key: '',
                  clear_api_key: !mpCfg.clear_api_key,
                })
              }
              className={mpCfg.clear_api_key ? btnDangerToolbarCls : btnSecondaryCls}
            >
              {mpCfg.clear_api_key ? '保存时清空' : '清空密钥'}
            </button>
            <button
              type="button"
              disabled={testingMp || !mpCfg.host.trim() || Boolean(hostError)}
              aria-busy={testingMp || undefined}
              onClick={onTestConnection}
              className={btnSecondaryCls}
            >
              {testingMp ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <PlugZap className="h-3.5 w-3.5" aria-hidden="true" />
              )}
              测试连接
            </button>
            <button
              type="button"
              disabled={syncingMp || !mpCfg.host.trim() || Boolean(hostError)}
              aria-busy={syncingMp || undefined}
              onClick={onSyncTemplates}
              className={btnSecondaryCls}
            >
              {syncingMp ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <Download className="h-3.5 w-3.5" aria-hidden="true" />
              )}
              一键同步模板
            </button>
          </div>
        </FormRow>

        <FormRow
          label="入库识别兜底"
          tip="仅当 Emby 与本地模板仍缺评分/制作组/横版图时短超时查询 MP"
          extra="超时或 MP 不可达会自动静默降级，绝不阻塞 Emby 入库通知。"
        >
          <div className="pt-1">
            <Switch
              checked={mpCfg.enable_recognize_fallback}
              onChange={(v) => onChangeMpCfg({ ...mpCfg, enable_recognize_fallback: v })}
            />
          </div>
        </FormRow>

        {mpCfg.enable_recognize_fallback && (
          <FormRow
            label="兜底超时 (秒)"
            error={timeoutInvalid ? '请输入 1–15 之间的整数秒数' : undefined}
            tip="建议保持 2–5 秒，支持 1–15 秒，避免拖慢入库通知"
          >
            <FieldInput
              type="text"
              inputMode="numeric"
              value={timeoutText}
              onChange={(e) => {
                const raw = e.target.value;
                setTimeoutText(raw);
                const parsed = parseTimeoutDraft(raw);
                if (parsed !== null) {
                  onChangeMpCfg({
                    ...mpCfg,
                    timeout_seconds: parsed,
                  });
                }
              }}
              onBlur={() => {
                const resolved = resolveTimeoutOnBlur(timeoutText, mpCfg.timeout_seconds);
                setTimeoutText(String(resolved));
                if (resolved !== mpCfg.timeout_seconds) {
                  onChangeMpCfg({
                    ...mpCfg,
                    timeout_seconds: resolved,
                  });
                }
              }}
              className={`${inputCls} w-28 font-mono tabular-nums`}
            />
          </FormRow>
        )}
      </div>
    </Panel>
  );
}
