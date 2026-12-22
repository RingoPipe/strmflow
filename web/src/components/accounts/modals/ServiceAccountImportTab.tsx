import React, { useState } from 'react';
import { FolderUp, Loader2, ShieldCheck } from 'lucide-react';
import type { AccountPool } from '../../../types';
import { accountsApi } from '../../../api/accounts';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import { FieldInput, FieldTextarea, FormRow, Switch } from '../../ui/FormControls';
import { Panel } from '../../ui/Layout';
import { btnPrimaryCls, btnSecondaryCls, inputCls, selectCls, textareaCls } from '../../ui/styles';
import { getErrorMessage } from '../../../utils/error';

export function ServiceAccountImportTab({
  pools,
  onImported,
  notify,
}: {
  pools: AccountPool[];
  onImported: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [saText, setSaText] = useState('');
  const [loadedFileCount, setLoadedFileCount] = useState(0);
  const [namePrefix, setNamePrefix] = useState('');
  const [readOnlyLock, setReadOnlyLock] = useState(true);
  const [qpsLimit, setQpsLimit] = useState('');
  const [poolMode, setPoolMode] = useState<'none' | 'existing' | 'new'>('new');
  const [targetPoolId, setTargetPoolId] = useState(pools[0]?.id || '');
  const [newPoolName, setNewPoolName] = useState('SA 并发只读池');
  const [busy, setBusy] = useState(false);
  const fieldErrors = useFieldErrors<'saText'>();

  const handleFilesSelected = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const files = Array.from(e.target.files || []);
    if (files.length === 0) return;
    try {
      const parsedObjs: unknown[] = [];
      for (const f of files) {
        const text = await f.text();
        const obj = JSON.parse(text);
        if (Array.isArray(obj)) parsedObjs.push(...obj);
        else parsedObjs.push(obj);
      }
      setSaText(JSON.stringify(parsedObjs, null, 2));
      fieldErrors.clearField('saText');
      setLoadedFileCount(files.length);
      notify('info', `已读取 ${files.length} 个 SA JSON 文件，共 ${parsedObjs.length} 条记录`);
    } catch (err: unknown) {
      notify('error', `解析 JSON 文件失败：${getErrorMessage(err)}`);
    } finally {
      e.target.value = '';
    }
  };

  const handleImport = async () => {
    if (
      !fieldErrors.validate(() => ({
        saText: !saText.trim() ? '请先选择 SA JSON 文件或粘贴 JSON 内容' : undefined,
      }))
    ) {
      notify('error', '请先选择 SA JSON 文件或粘贴 JSON 内容');
      return;
    }
    setBusy(true);
    try {
      const qpsNum = qpsLimit.trim() ? Number(qpsLimit.trim()) : null;
      const res = await accountsApi.importServiceAccounts({
        sa_json_text: saText,
        name_prefix: namePrefix.trim(),
        read_only_lock: readOnlyLock,
        qps_limit: qpsNum && qpsNum > 0 ? qpsNum : null,
        pool_id: poolMode === 'existing' ? targetPoolId : '',
        new_pool_name: poolMode === 'new' ? newPoolName.trim() : '',
      });
      notify('success', `导入完成：新增 ${res.created} 个，更新 ${res.updated} 个 Service Account`);
      setSaText('');
      setLoadedFileCount(0);
      await onImported();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, 'SA 批量导入失败'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Panel
      title="批量导入 Google Service Account (SA) JSON"
      right={
        <span className="inline-flex items-center gap-1 text-xs text-ink-success">
          <ShieldCheck className="h-3.5 w-3.5" /> 私钥落库后自动脱敏，接口不回显
        </span>
      }
    >
      <div className="space-y-2">
        <FormRow label="选择 JSON 文件" tip="支持多选 .json 文件本地合并导入" group>
          <div className="flex flex-wrap items-center gap-2.5">
            <label className={`${btnSecondaryCls} cursor-pointer`}>
              <FolderUp className="h-3.5 w-3.5" />
              批量选择 .json 文件
              <input
                type="file"
                multiple
                accept=".json,application/json"
                onChange={(e) => void handleFilesSelected(e)}
                className="hidden"
              />
            </label>
            {loadedFileCount > 0 && (
              <span className="text-xs text-ink-info font-medium">
                已载入 {loadedFileCount} 个文件
              </span>
            )}
          </div>
        </FormRow>

        <FormRow
          label="SA JSON 内容"
          required
          error={fieldErrors.errors.saText}
          tip="支持单对象、数组或多段 JSON"
          extra="导入前自动校验私钥格式。"
        >
          <FieldTextarea
            rows={7}
            value={saText}
            onChange={(e) => {
              setSaText(e.target.value);
              fieldErrors.clearField('saText');
            }}
            placeholder={`{\n  "type": "service_account",\n  "project_id": "my-gcp-project",\n  "client_email": "sa-01@my-gcp-project.iam.gserviceaccount.com",\n  "private_key": "-----BEGIN PRIVATE KEY-----\\n...\\n-----END PRIVATE KEY-----\\n"\n}`}
            className={`${textareaCls} font-mono text-xs`}
          />
        </FormRow>

        <FormRow label="账号备注前缀">
          <FieldInput
            value={namePrefix}
            onChange={(e) => setNamePrefix(e.target.value)}
            placeholder="留空自动使用邮箱前缀 + Project ID"
            className={inputCls}
          />
        </FormRow>

        <FormRow label="单号 QPS 上限" tip="每号独立限流，留空继承全局 QPS">
          <FieldInput
            type="number"
            step="0.5"
            min="0.5"
            max="50"
            value={qpsLimit}
            onChange={(e) => setQpsLimit(e.target.value)}
            placeholder="留空继承全局默认（建议 4~8）"
            className={inputCls}
          />
        </FormRow>

        <FormRow label="只读保护锁">
          <div className="pt-1">
            <Switch
              checked={readOnlyLock}
              onChange={setReadOnlyLock}
              label={
                readOnlyLock
                  ? '开启只读锁（签发 drive.readonly 令牌）'
                  : '允许读写（签发 drive 令牌）'
              }
            />
          </div>
        </FormRow>

        <FormRow label="自动加入号池" group>
          <div className="space-y-2">
            <div className="flex flex-wrap gap-4 text-xs text-slate-700 dark:text-zinc-300 pt-1">
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="radio"
                  name="saPoolMode"
                  checked={poolMode === 'new'}
                  onChange={() => setPoolMode('new')}
                />
                自动创建新号池
              </label>
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="radio"
                  name="saPoolMode"
                  checked={poolMode === 'existing'}
                  disabled={pools.length === 0}
                  onChange={() => {
                    setPoolMode('existing');
                    if (!targetPoolId && pools[0]) setTargetPoolId(pools[0].id);
                  }}
                />
                追加到已有号池
              </label>
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="radio"
                  name="saPoolMode"
                  checked={poolMode === 'none'}
                  onChange={() => setPoolMode('none')}
                />
                仅导入账号
              </label>
            </div>
            {poolMode === 'new' && (
              <input
                value={newPoolName}
                onChange={(e) => setNewPoolName(e.target.value)}
                placeholder="新号池名称"
                aria-label="新号池名称"
                className={inputCls}
              />
            )}
            {poolMode === 'existing' && pools.length > 0 && (
              <select
                value={targetPoolId}
                onChange={(e) => setTargetPoolId(e.target.value)}
                aria-label="选择目标号池"
                className={selectCls}
              >
                {pools.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}（现有 {p.account_ids.length} 号）
                  </option>
                ))}
              </select>
            )}
          </div>
        </FormRow>

        <div className="flex justify-end pt-3">
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleImport()}
            className={btnPrimaryCls}
          >
            {busy ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <FolderUp className="h-3.5 w-3.5" />
            )}
            校验私钥并批量导入
          </button>
        </div>
      </div>
    </Panel>
  );
}
