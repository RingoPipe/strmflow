import { useEffect } from 'react';
import type { ModuleTabKey } from '../types/common';
import { authApi } from '../api/auth';
import { setBrandIcon } from '../stores/brandIconStore';
import { usePageSubTitle } from '../stores/pageTitleStore';
import { MODULE_TAB_LABELS } from '../components/shell/navConfig';

interface UseAppShellEffectsOptions {
  authRequired: boolean;
  activeTab: ModuleTabKey;
  brandIcon?: string;
  onToggleCommandPalette: () => void;
}

export function useAppShellEffects({
  authRequired,
  activeTab,
  brandIcon,
  onToggleCommandPalette,
}: UseAppShellEffectsOptions) {
  const pageSubTitle = usePageSubTitle();

  useEffect(() => {
    if (brandIcon) {
      setBrandIcon(brandIcon);
    }
  }, [brandIcon]);

  useEffect(() => {
    if (!authRequired) return;
    let active = true;
    const controller = new AbortController();
    const probe = authApi.authStatus?.({ signal: controller.signal });
    if (!probe || typeof probe.then !== 'function') {
      return;
    }
    probe
      .then((res) => {
        if (active && res?.brand_icon) {
          setBrandIcon(res.brand_icon);
        }
      })
      .catch(() => {
        // Ignore transient status probe errors on login view.
      });
    return () => {
      active = false;
      controller.abort();
    };
  }, [authRequired]);

  useEffect(() => {
    if (authRequired) {
      document.title = '登录 · StrmFlow';
      return;
    }
    const label = MODULE_TAB_LABELS[activeTab];
    if (label && pageSubTitle) {
      document.title = `${pageSubTitle} · ${label} · StrmFlow`;
    } else {
      document.title = label ? `${label} · StrmFlow` : 'StrmFlow';
    }
  }, [activeTab, authRequired, pageSubTitle]);

  useEffect(() => {
    if (authRequired) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.isComposing || event.altKey) return;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        onToggleCommandPalette();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [authRequired, onToggleCommandPalette]);
}
