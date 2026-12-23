import type React from 'react';
import { useState } from 'react';
import type { AccountPool } from '../../../../types/accounts';
import { accountsApi } from '../../../../api/accounts';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import { notify } from '../../../../stores/toastStore';
import { getErrorMessage } from '../../../../utils/error';
import {
  buildSaImportPayload,
  DEFAULT_NEW_POOL_NAME,
  parseSaJsonFiles,
  SA_TEXT_REQUIRED_ERROR,
  type SaPoolMode,
  validateSaJsonText,
} from './saImportHelpers';

interface UseServiceAccountImportParams {
  pools: AccountPool[];
  onImported: () => Promise<void>;
}

export function useServiceAccountImport({ pools, onImported }: UseServiceAccountImportParams) {
  const [saText, setSaText] = useState('');
  const [loadedFileCount, setLoadedFileCount] = useState(0);
  const [namePrefix, setNamePrefix] = useState('');
  const [readOnlyLock, setReadOnlyLock] = useState(true);
  const [qpsLimit, setQpsLimit] = useState('');
  const [poolMode, setPoolMode] = useState<SaPoolMode>('new');
  const [targetPoolId, setTargetPoolId] = useState(pools[0]?.id || '');
  const [newPoolName, setNewPoolName] = useState(DEFAULT_NEW_POOL_NAME);
  const [busy, setBusy] = useState(false);
  const fieldErrors = useFieldErrors<'saText'>();

  const handleSaTextChange = (nextValue: string) => {
    setSaText(nextValue);
    fieldErrors.clearField('saText');
  };

  const handlePoolModeChange = (nextMode: SaPoolMode) => {
    setPoolMode(nextMode);
    if (nextMode === 'existing' && !targetPoolId && pools[0]) {
      setTargetPoolId(pools[0].id);
    }
  };

  const handleFilesSelected = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const files = Array.from(e.target.files || []);
    if (files.length === 0) return;
    try {
      const parsed = await parseSaJsonFiles(files);
      setSaText(parsed.jsonText);
      fieldErrors.clearField('saText');
      setLoadedFileCount(parsed.fileCount);
      notify('info', `已读取 ${parsed.fileCount} 个 SA JSON 文件，共 ${parsed.recordCount} 条记录`);
    } catch (err: unknown) {
      notify('error', `解析 JSON 文件失败：${getErrorMessage(err)}`);
    } finally {
      e.target.value = '';
    }
  };

  const handleImport = async () => {
    if (
      !fieldErrors.validate(() => ({
        saText: validateSaJsonText(saText),
      }))
    ) {
      notify('error', SA_TEXT_REQUIRED_ERROR);
      return;
    }
    setBusy(true);
    try {
      const payload = buildSaImportPayload({
        saText,
        namePrefix,
        readOnlyLock,
        qpsLimit,
        poolMode,
        targetPoolId,
        newPoolName,
      });
      const res = await accountsApi.importServiceAccounts(payload);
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

  return {
    saText,
    loadedFileCount,
    namePrefix,
    setNamePrefix,
    readOnlyLock,
    setReadOnlyLock,
    qpsLimit,
    setQpsLimit,
    poolMode,
    targetPoolId,
    setTargetPoolId,
    newPoolName,
    setNewPoolName,
    busy,
    saTextError: fieldErrors.errors.saText,
    handleSaTextChange,
    handlePoolModeChange,
    handleFilesSelected,
    handleImport,
  };
}
