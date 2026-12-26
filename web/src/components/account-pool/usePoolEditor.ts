import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { accountsApi } from '../../api/accounts';
import { serializeNormalized } from '../../hooks/useConfigDraft';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import type { GoogleAccount } from '../../types/accounts';
import { getErrorMessage } from '../../utils/error';
import type { EditingPoolDraft } from '../accounts/modals/PoolEditorModal';
import { createNewPoolDraft, normalizeCooldownBaseSecs } from './accountPoolHelpers';

export function usePoolEditor(accounts: GoogleAccount[]) {
  const [editingPool, setEditingPoolState] = useState<EditingPoolDraft | null>(null);
  const [editingPoolBaselineKey, setEditingPoolBaselineKey] = useState<string | null>(null);
  const [poolFieldErrors, setPoolFieldErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const editingPoolRef = useRef<EditingPoolDraft | null>(editingPool);
  editingPoolRef.current = editingPool;
  const savingRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const setEditingPool = useCallback((next: EditingPoolDraft | null) => {
    if (savingRef.current) return;
    if (!next) {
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

  const openNewPool = useCallback(() => {
    setEditingPool(createNewPoolDraft(accounts));
  }, [accounts, setEditingPool]);

  const toggleMember = useCallback(
    (aid: string) => {
      const current = editingPoolRef.current;
      if (!current || savingRef.current) return;
      const exists = current.account_ids.includes(aid);
      setEditingPool({
        ...current,
        account_ids: exists
          ? current.account_ids.filter((x) => x !== aid)
          : [...current.account_ids, aid],
      });
    },
    [setEditingPool]
  );

  const handleSavePool = async () => {
    const current = editingPoolRef.current;
    if (!current || savingRef.current) return;
    const trimmedName = current.name.trim();
    if (!trimmedName) {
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
        name: trimmedName,
        description: current.description.trim(),
        cooldown_base_secs: normalizeCooldownBaseSecs(current.cooldown_base_secs),
      });
      notify('success', `号池「${trimmedName}」已保存`);
      editingPoolRef.current = null;
      if (mountedRef.current) {
        setEditingPoolState(null);
        setEditingPoolBaselineKey(null);
        setPoolFieldErrors({});
      }
      await refreshAccountsDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '保存号池失败'));
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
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
