import { useCallback, useMemo, useRef, useState } from 'react';
import { accountsApi } from '../../api/accounts';
import { serializeNormalized } from '../../hooks/useConfigDraft';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import type { GoogleAccount } from '../../types/accounts';
import { getErrorMessage } from '../../utils/error';
import type { EditingPoolDraft } from '../accounts/modals/PoolEditorModal';
import { createNewPoolDraft } from './accountPoolHelpers';

export function usePoolEditor(accounts: GoogleAccount[]) {
  const [editingPool, setEditingPoolState] = useState<EditingPoolDraft | null>(null);
  const [editingPoolBaselineKey, setEditingPoolBaselineKey] = useState<string | null>(null);
  const [poolFieldErrors, setPoolFieldErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const editingPoolRef = useRef<EditingPoolDraft | null>(editingPool);
  editingPoolRef.current = editingPool;
  const savingRef = useRef(false);

  const setEditingPool = useCallback((next: EditingPoolDraft | null) => {
    if (!next) {
      if (savingRef.current) return;
      editingPoolRef.current = null;
      setEditingPoolState(null);
      setEditingPoolBaselineKey(null);
      setPoolFieldErrors({});
      return;
    }
    const prev = editingPoolRef.current;
    editingPoolRef.current = next;
    if (!prev || prev.id !== next.id) {
      setEditingPoolBaselineKey(serializeNormalized(next));
      setPoolFieldErrors({});
    } else if (prev.name !== next.name) {
      setPoolFieldErrors((curr) => {
        if (!curr.name) return curr;
        const rest = { ...curr };
        delete rest.name;
        return rest;
      });
    }
    setEditingPoolState(next);
  }, []);

  const isEditingPoolDirty = useMemo(() => {
    if (!editingPool || editingPoolBaselineKey === null) return false;
    return serializeNormalized(editingPool) !== editingPoolBaselineKey;
  }, [editingPool, editingPoolBaselineKey]);

  const openNewPool = () => {
    setEditingPool(createNewPoolDraft(accounts));
  };

  const toggleMember = (aid: string) => {
    if (!editingPool) return;
    const exists = editingPool.account_ids.includes(aid);
    setEditingPool({
      ...editingPool,
      account_ids: exists
        ? editingPool.account_ids.filter((x) => x !== aid)
        : [...editingPool.account_ids, aid],
    });
  };

  const handleSavePool = async () => {
    const current = editingPoolRef.current;
    if (!current || savingRef.current) return;
    if (!current.name.trim()) {
      setPoolFieldErrors({ name: '请填写号池名称' });
      notify('error', '请填写号池名称');
      return;
    }
    setPoolFieldErrors({});
    savingRef.current = true;
    setSaving(true);
    try {
      await accountsApi.savePool({
        ...current,
        name: current.name.trim(),
        description: current.description.trim(),
      });
      notify('success', `号池「${current.name.trim()}」已保存`);
      editingPoolRef.current = null;
      setEditingPoolState(null);
      setEditingPoolBaselineKey(null);
      setPoolFieldErrors({});
      await refreshAccountsDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '保存号池失败'));
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  return {
    editingPool,
    setEditingPool,
    isEditingPoolDirty,
    poolFieldErrors,
    saving,
    openNewPool,
    toggleMember,
    handleSavePool,
  };
}
