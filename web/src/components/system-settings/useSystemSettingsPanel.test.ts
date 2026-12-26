import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as appDomainsStore from '../../stores/appDomainsStore';
import * as brandIconStore from '../../stores/brandIconStore';
import { getToasts } from '../../stores/toastStore';
import { makeConfig } from '../../test/fixtures';
import type { AppConfig } from '../../types/config';
import { useSystemSettingsPanel } from './useSystemSettingsPanel';

describe('useSystemSettingsPanel', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('initializes state, handles open-settings-section events, patches defs, and parses allowlist text', () => {
    const initial = makeConfig({
      strm_defaults: undefined,
      server: {
        ...makeConfig().server,
        outbound_allowlist: ['127.0.0.1', 'emby'],
      },
    });

    const { result, rerender } = renderHook(
      ({ cfg }: { cfg: AppConfig }) => useSystemSettingsPanel(cfg),
      { initialProps: { cfg: initial } }
    );

    expect(result.current.sec).toBe('auth');
    expect(result.current.activeSectionLabel).toBe('常规与访问鉴权');
    expect(result.current.allowlistText).toBe('127.0.0.1\nemby');
    expect(result.current.isDirty).toBe(false);

    // Non-CustomEvent and invalid section details are ignored
    act(() => {
      window.dispatchEvent(new Event('strmflow:open-settings-section'));
      window.dispatchEvent(
        new CustomEvent('strmflow:open-settings-section', { detail: 'nonexistent' })
      );
      window.dispatchEvent(new CustomEvent('strmflow:open-settings-section', { detail: 123 }));
    });
    expect(result.current.sec).toBe('auth');

    // Valid CustomEvent switches active section
    act(() => {
      window.dispatchEvent(new CustomEvent('strmflow:open-settings-section', { detail: 'update' }));
    });
    expect(result.current.sec).toBe('update');
    expect(result.current.activeSectionLabel).toBe('版本与系统更新');

    // Patching strm_defaults marks defaults section dirty
    act(() => {
      result.current.setDefs({ default_min_video_size_mb: 42 });
    });
    expect(result.current.defs.default_min_video_size_mb).toBe(42);
    expect(result.current.sectionDirty.defaults).toBe(true);
    expect(result.current.isDirty).toBe(true);

    // Updating allowlist text parses entries into draft.server.outbound_allowlist
    act(() => {
      result.current.handleAllowlistTextChange('10.0.0.0/8, plex; jellyfin');
    });
    expect(result.current.allowlistText).toBe('10.0.0.0/8, plex; jellyfin');
    expect(result.current.draft.server.outbound_allowlist).toEqual([
      '10.0.0.0/8',
      'plex',
      'jellyfin',
    ]);
    expect(result.current.sectionDirty.network).toBe(true);

    // External config sync updates allowlistText when clean
    act(() => {
      result.current.handleDiscard();
    });
    expect(result.current.isDirty).toBe(false);

    const updatedRemote = makeConfig({
      server: {
        ...makeConfig().server,
        outbound_allowlist: ['192.168.1.10'],
      },
    });
    rerender({ cfg: updatedRemote });
    expect(result.current.allowlistText).toBe('192.168.1.10');
  });

  it('validates blank username, handles save success and error, restores config, and resets brand icon on discard or unmount', async () => {
    const initial = makeConfig({
      server: {
        ...makeConfig().server,
        brand_icon: 'monochrome-loop',
      },
    });
    const saveSpy = vi.spyOn(appDomainsStore, 'saveAppConfig').mockResolvedValue(initial);
    const brandSpy = vi.spyOn(brandIconStore, 'setBrandIcon').mockReturnValue('monochrome-loop');

    const { result, unmount } = renderHook(() => useSystemSettingsPanel(initial));

    // Blank username blocks save with validation toast
    act(() => {
      result.current.setDraft({
        ...result.current.draft,
        auth: { ...result.current.draft.auth, username: '   ' },
      });
    });

    await act(async () => {
      await result.current.handleSave();
    });
    expect(saveSpy).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '管理员账号不能为空' })
    );

    // Valid draft saves and persists brand icon
    act(() => {
      result.current.setDraft({
        ...result.current.draft,
        auth: { ...result.current.draft.auth, username: 'ops' },
        server: { ...result.current.draft.server, brand_icon: 'monochrome-loop' },
      });
    });

    await act(async () => {
      await result.current.handleSave();
    });
    expect(saveSpy).toHaveBeenCalledTimes(1);
    expect(brandSpy).toHaveBeenCalledWith('monochrome-loop');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '系统设置已保存' })
    );
    expect(result.current.saving).toBe(false);

    // Save rejection surfaces error toast and clears saving flag
    saveSpy.mockRejectedValueOnce(new Error('保存失败'));
    await act(async () => {
      await result.current.handleSave();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '保存失败' })
    );
    expect(result.current.saving).toBe(false);

    // Discard restores saved brand icon without persisting locally
    brandSpy.mockClear();
    act(() => {
      result.current.handleDiscard();
    });
    expect(brandSpy).toHaveBeenCalledWith('monochrome-loop', { persistLocal: false });

    // Restore config delegates to saveAppConfig with restore option
    const backupCfg = makeConfig({
      server: { ...makeConfig().server, public_url: 'https://backup.example.com' },
    });
    await act(async () => {
      await result.current.handleRestoreConfig(backupCfg);
    });
    expect(saveSpy).toHaveBeenLastCalledWith(backupCfg, { restore: true });

    // Unmount restores saved brand icon
    brandSpy.mockClear();
    unmount();
    expect(brandSpy).toHaveBeenCalledWith('monochrome-loop', { persistLocal: false });
  });

  it('deduplicates concurrent saves, switches back to auth on blank username, and updates statusAnnouncement', async () => {
    const initial = makeConfig();
    let resolveSave!: (cfg: AppConfig) => void;
    const saveSpy = vi.spyOn(appDomainsStore, 'saveAppConfig').mockImplementation(
      () =>
        new Promise<AppConfig>((resolve) => {
          resolveSave = resolve;
        })
    );

    const { result } = renderHook(() => useSystemSettingsPanel(initial));

    // Switch to network tab and clear username -> saving jumps back to auth tab
    act(() => {
      result.current.setSec('network');
      result.current.setDraft({
        ...result.current.draft,
        auth: { ...result.current.draft.auth, username: '' },
      });
    });

    await act(async () => {
      await result.current.handleSave();
    });
    expect(result.current.sec).toBe('auth');
    expect(result.current.statusAnnouncement).toBe('管理员账号不能为空');
    expect(saveSpy).not.toHaveBeenCalled();

    // Restore valid username and invoke two concurrent saves
    act(() => {
      result.current.setDraft({
        ...result.current.draft,
        auth: { ...result.current.draft.auth, username: 'admin2' },
      });
    });

    let firstSave!: Promise<void>;
    let secondSave!: Promise<void>;
    act(() => {
      firstSave = result.current.handleSave();
      secondSave = result.current.handleSave();
    });
    expect(saveSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveSave(initial);
      await Promise.all([firstSave, secondSave]);
    });
    expect(result.current.statusAnnouncement).toBe('系统设置已保存');

    act(() => {
      result.current.handleDiscard();
    });
    expect(result.current.statusAnnouncement).toBe('已放弃未保存的修改');
  });

  it('blocks save on invalid proxy/URL/cron/watchtower fields, scrubs secrets in errors, and guards restore during save', async () => {
    const initial = makeConfig();
    let resolveSave!: (cfg: AppConfig) => void;
    const saveSpy = vi.spyOn(appDomainsStore, 'saveAppConfig').mockImplementation(
      () =>
        new Promise<AppConfig>((resolve) => {
          resolveSave = resolve;
        })
    );

    const { result } = renderHook(() => useSystemSettingsPanel(initial));

    // Invalid proxy URL switches to network tab and blocks save
    act(() => {
      result.current.setDraft((prev) => ({
        ...prev,
        google: { ...prev.google, proxy_url: 'ftp://bad-proxy:21' },
      }));
    });
    await act(async () => {
      await result.current.handleSave();
    });
    expect(result.current.sec).toBe('network');
    expect(saveSpy).not.toHaveBeenCalled();

    // Fix proxy, break Watchtower URL -> switches to update tab and blocks save
    act(() => {
      result.current.setDraft((prev) => ({
        ...prev,
        google: { ...prev.google, proxy_url: 'http://alice:super-secret@proxy.local:7890' },
        update: { ...(prev.update || initial.update!), watchtower_url: 'javascript:alert(1)' },
      }));
    });
    await act(async () => {
      await result.current.handleSave();
    });
    expect(result.current.sec).toBe('update');
    expect(saveSpy).not.toHaveBeenCalled();

    // Fix Watchtower URL and trigger a failing save whose error leaks credentials & token
    act(() => {
      result.current.setDraft((prev) => ({
        ...prev,
        auth: { ...prev.auth, api_token: 'tok-secret-9999' },
        update: { ...(prev.update || initial.update!), watchtower_url: '' },
      }));
    });
    saveSpy.mockRejectedValueOnce(
      new Error(
        'connect failed via http://alice:super-secret@proxy.local:7890 with Bearer tok-secret-9999'
      )
    );
    await act(async () => {
      await result.current.handleSave();
    });
    expect(result.current.statusAnnouncement).not.toContain('super-secret');
    expect(result.current.statusAnnouncement).not.toContain('tok-secret-9999');
    const toasts = getToasts();
    expect(toasts[toasts.length - 1]?.text).not.toContain('super-secret');
    expect(toasts[toasts.length - 1]?.text).not.toContain('tok-secret-9999');

    // Concurrent restore while save is in flight is rejected
    let inFlightSave!: Promise<void>;
    act(() => {
      inFlightSave = result.current.handleSave();
    });
    await expect(result.current.handleRestoreConfig(makeConfig())).rejects.toThrow(
      '当前有保存或恢复任务正在进行，请稍后重试'
    );

    await act(async () => {
      resolveSave(initial);
      await inFlightSave;
    });
  });
});
