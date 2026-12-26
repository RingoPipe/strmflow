import { useEffect, useMemo, useRef, useState } from 'react';
import type { AppConfig, StrmDefaultsConfig } from '../../types/config';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { saveAppConfig } from '../../stores/appDomainsStore';
import { setBrandIcon } from '../../stores/brandIconStore';
import { useSubPageTitle } from '../../stores/pageTitleStore';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import {
  computeSectionDirty,
  formatOutboundAllowlist,
  normalizeSystemConfig,
  parseOutboundAllowlist,
} from './systemSettingsHelpers';
import { DEFAULT_STRM_DEFS, SETTINGS_SECTIONS, type SettingsSection } from './systemSettingsTypes';

function isSettingsSection(value: unknown): value is SettingsSection {
  return typeof value === 'string' && SETTINGS_SECTIONS.some((s) => s.key === value);
}

export function useSystemSettingsPanel(config: AppConfig) {
  const [sec, setSec] = useState<SettingsSection>('auth');
  const [allowlistText, setAllowlistText] = useState<string>(() =>
    formatOutboundAllowlist(config.server.outbound_allowlist)
  );
  const { draft, setDraft, isDirty, reset, runSave } = useConfigDraft(config, {
    select: normalizeSystemConfig,
    onSync: (synced) => {
      setAllowlistText(formatOutboundAllowlist(synced.server.outbound_allowlist));
    },
  });
  const [saving, setSaving] = useState(false);
  const [statusAnnouncement, setStatusAnnouncement] = useState('');
  const savingRef = useRef(false);
  const mountedRef = useRef(true);
  const savedBrandIconRef = useRef(config.server.brand_icon);
  savedBrandIconRef.current = config.server.brand_icon;

  const activeSectionLabel = SETTINGS_SECTIONS.find((s) => s.key === sec)?.label ?? null;

  useSubPageTitle(activeSectionLabel);
  useUnsavedChangesGuard(isDirty, { label: '系统设置' });

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      setBrandIcon(savedBrandIconRef.current, { persistLocal: false });
    };
  }, []);

  useEffect(() => {
    const handler = (ev: Event) => {
      if (!(ev instanceof CustomEvent)) return;
      if (isSettingsSection(ev.detail)) {
        setSec(ev.detail);
      }
    };
    window.addEventListener('strmflow:open-settings-section', handler);
    return () => window.removeEventListener('strmflow:open-settings-section', handler);
  }, []);

  const sectionDirty = useMemo(() => computeSectionDirty(config, draft), [config, draft]);

  const defs = draft.strm_defaults || DEFAULT_STRM_DEFS;
  const setDefs = (patch: Partial<StrmDefaultsConfig>) =>
    setDraft((prev) => ({
      ...prev,
      strm_defaults: { ...(prev.strm_defaults || DEFAULT_STRM_DEFS), ...patch },
    }));

  const handleAllowlistTextChange = (raw: string) => {
    setAllowlistText(raw);
    setDraft((prev) => ({
      ...prev,
      server: {
        ...prev.server,
        outbound_allowlist: parseOutboundAllowlist(raw),
      },
    }));
  };

  const handleSave = async () => {
    if (savingRef.current) return;
    if (!draft.auth.username.trim()) {
      setSec('auth');
      setStatusAnnouncement('管理员账号不能为空');
      notify('error', '管理员账号不能为空');
      return;
    }
    savingRef.current = true;
    setSaving(true);
    try {
      await runSave(async () => {
        await saveAppConfig(draft);
      });
      savedBrandIconRef.current = draft.server.brand_icon;
      setBrandIcon(draft.server.brand_icon);
      if (mountedRef.current) {
        setStatusAnnouncement('系统设置已保存');
      }
      notify('success', '系统设置已保存');
    } catch (e: unknown) {
      const message = getErrorMessage(e);
      if (mountedRef.current) {
        setStatusAnnouncement(message);
      }
      notify('error', message);
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  };

  const handleDiscard = () => {
    reset();
    setBrandIcon(config.server.brand_icon, { persistLocal: false });
    setStatusAnnouncement('已放弃未保存的修改');
  };

  const handleRestoreConfig = async (parsed: AppConfig) => {
    await runSave(async () => {
      await saveAppConfig(parsed, { restore: true });
    });
  };

  return {
    sec,
    setSec,
    activeSectionLabel,
    draft,
    setDraft,
    allowlistText,
    isDirty,
    saving,
    statusAnnouncement,
    sectionDirty,
    defs,
    setDefs,
    handleAllowlistTextChange,
    handleSave,
    handleDiscard,
    handleRestoreConfig,
  };
}
