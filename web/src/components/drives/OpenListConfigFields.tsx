import { Loader2, PlugZap } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { drivesApi } from '../../api/drives';
import type { OpenListSourceConfig, SourceTestResult } from '../../types/drives';
import { getErrorMessage } from '../../utils/error';
import { FieldInput, FormRow, Switch } from '../ui/FormControls';
import { btnSecondaryCls, inputCls } from '../ui/styles';
import {
  clampOpenListQps,
  OPENLIST_QPS_MAX,
  OPENLIST_QPS_MIN,
  toSafeNonNegativeInt,
  validateOpenListHost,
} from './driveHelpers';

interface OpenListConfigFieldsProps {
  config: OpenListSourceConfig;
  driveIdForTest?: string;
  hostError?: string;
  isEdit?: boolean;
  onChange: (next: OpenListSourceConfig) => void;
}

export function OpenListConfigFields({
  config,
  driveIdForTest,
  hostError,
  isEdit = false,
  onChange,
}: OpenListConfigFieldsProps) {
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<{ ok: boolean; text: string } | null>(null);
  const testingRef = useRef(false);
  const testSeqRef = useRef(0);
  const isMountedRef = useRef(true);

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      testSeqRef.current += 1;
      testingRef.current = false;
    };
  }, []);

  const patch = (partial: Partial<OpenListSourceConfig>) => {
    testSeqRef.current += 1;
    testingRef.current = false;
    setTesting(false);
    setTestResult(null);
    onChange({ ...config, ...partial });
  };

  const handleTestConnection = async () => {
    if (testingRef.current || !config.host.trim()) return;
    const hostValidationError = validateOpenListHost(config.host);
    if (hostValidationError) {
      setTestResult({ ok: false, text: hostValidationError });
      return;
    }
    testingRef.current = true;
    const seq = ++testSeqRef.current;
    setTesting(true);
    setTestResult(null);
    try {
      const res: SourceTestResult = await drivesApi.testSource({
        provider_type: 'open_list',
        provider_config_json: JSON.stringify(config),
        drive_id: driveIdForTest,
      });
      if (!isMountedRef.current || testSeqRef.current !== seq) return;
      const sampleCount = toSafeNonNegativeInt(res?.sample_entries);
      setTestResult({
        ok: true,
        text: `${res?.message || '连接成功'}（版本 ${res?.version || '未知'}，抽样 ${sampleCount} 项）`,
      });
    } catch (err: unknown) {
      if (!isMountedRef.current || testSeqRef.current !== seq) return;
      setTestResult({
        ok: false,
        text: getErrorMessage(err),
      });
    } finally {
      if (testSeqRef.current === seq) {
        testingRef.current = false;
        if (isMountedRef.current) {
          setTesting(false);
        }
      }
    }
  };

  return (
    <>
      <FormRow
        label="OpenList 服务地址"
        required
        error={hostError}
        tip="例如 http://127.0.0.1:5244 或 https://alist.example.com"
      >
        <FieldInput
          value={config.host}
          onChange={(e) => patch({ host: e.target.value })}
          placeholder="http://127.0.0.1:5244"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="API Token"
        tip={
          isEdit
            ? '保持 *** 表示沿用已保存令牌；清空则匿名访问'
            : 'OpenList / Alist 管理令牌（可选）'
        }
      >
        <FieldInput
          type="password"
          value={config.token}
          onChange={(e) => patch({ token: e.target.value })}
          placeholder={isEdit ? '***（不修改）' : '留空则尝试公开访问'}
          autoComplete="off"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="浏览根目录" tip="挂载在 OpenList 中的起始路径，默认为 /">
        <FieldInput
          value={config.root_path}
          onChange={(e) => patch({ root_path: e.target.value })}
          placeholder="/"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="目录访问密码" tip="可选，仅当目标目录在 OpenList 中设置了访问密码时填写">
        <FieldInput
          type="password"
          value={config.password}
          onChange={(e) => patch({ password: e.target.value })}
          placeholder={isEdit ? '留空或保持 *** 表示不修改' : '可选'}
          autoComplete="off"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="请求限速 (QPS)" tip="建议 1 ~ 5（上限 20），避免触发上游网盘风控">
        <FieldInput
          type="number"
          min={OPENLIST_QPS_MIN}
          max={OPENLIST_QPS_MAX}
          step={0.5}
          value={config.qps_limit}
          onChange={(e) => {
            const val = Number.parseFloat(e.target.value);
            patch({ qps_limit: Number.isFinite(val) ? val : 1 });
          }}
          onBlur={(e) => {
            const val = Number.parseFloat(e.target.value);
            const clamped = clampOpenListQps(Number.isFinite(val) ? val : config.qps_limit, 1);
            if (clamped !== config.qps_limit) {
              patch({ qps_limit: clamped });
            }
          }}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="目录时间戳剪枝"
        tip="仅当上游网盘会更新父目录修改时间时启用；115/阿里/夸克等深层子目录变更可能漏扫，默认关闭"
      >
        <Switch
          checked={config.prune_unchanged_dirs}
          onChange={(v) => patch({ prune_unchanged_dirs: v })}
        />
      </FormRow>
      <FormRow
        label="强制刷新上游缓存"
        tip="全量拉取时向 OpenList 传递 refresh=true 绕过服务端目录缓存（会增加上游请求耗时）"
      >
        <Switch checked={config.force_refresh} onChange={(v) => patch({ force_refresh: v })} />
      </FormRow>
      <FormRow label="连接测试">
        <div className="space-y-2">
          <button
            type="button"
            disabled={testing || !config.host.trim()}
            aria-busy={testing || undefined}
            onClick={() => void handleTestConnection()}
            className={btnSecondaryCls}
          >
            {testing ? (
              <>
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                正在测试...
              </>
            ) : (
              <>
                <PlugZap className="h-3.5 w-3.5" aria-hidden="true" />
                测试 OpenList 连接
              </>
            )}
          </button>
          {testResult && (
            <p
              className={`text-xs break-words ${
                testResult.ok ? 'text-ink-success' : 'text-ink-danger'
              }`}
              role={testResult.ok ? 'status' : 'alert'}
            >
              {testResult.text}
            </p>
          )}
        </div>
      </FormRow>
    </>
  );
}
