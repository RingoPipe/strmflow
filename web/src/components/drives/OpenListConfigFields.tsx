import { Loader2, PlugZap } from 'lucide-react';
import { useState } from 'react';
import { drivesApi } from '../../api/drives';
import type { OpenListSourceConfig, SourceTestResult } from '../../types/drives';
import { getErrorMessage } from '../../utils/error';
import { FieldInput, FormRow, Switch } from '../ui/FormControls';
import { btnSecondaryCls, inputCls } from '../ui/styles';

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

  const patch = (partial: Partial<OpenListSourceConfig>) => {
    setTestResult(null);
    onChange({ ...config, ...partial });
  };

  const handleTestConnection = async () => {
    if (testing) return;
    setTesting(true);
    setTestResult(null);
    try {
      const res: SourceTestResult = await drivesApi.testSource({
        provider_type: 'open_list',
        provider_config_json: JSON.stringify(config),
        drive_id: driveIdForTest,
      });
      setTestResult({
        ok: true,
        text: `${res.message}（版本 ${res.version || '未知'}，抽样 ${res.sample_entries} 项）`,
      });
    } catch (err: unknown) {
      setTestResult({
        ok: false,
        text: getErrorMessage(err),
      });
    } finally {
      setTesting(false);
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
      <FormRow label="请求限速 (QPS)" tip="建议 2 ~ 8，避免触发上游网盘风控">
        <FieldInput
          type="number"
          min={0.5}
          max={50}
          step={0.5}
          value={config.qps_limit}
          onChange={(e) => {
            const val = Number.parseFloat(e.target.value);
            patch({ qps_limit: Number.isFinite(val) ? val : 5 });
          }}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="目录时间戳剪枝" tip="全量拉取时跳过修改时间未变化的已缓存子目录">
        <Switch
          checked={config.prune_unchanged_dirs}
          onChange={(v) => patch({ prune_unchanged_dirs: v })}
        />
      </FormRow>
      <FormRow label="连接测试">
        <div className="space-y-2">
          <button
            type="button"
            disabled={testing || !config.host.trim()}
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
              role="status"
            >
              {testResult.text}
            </p>
          )}
        </div>
      </FormRow>
    </>
  );
}
