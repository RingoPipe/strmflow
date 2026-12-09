import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useConfigDraft } from './useConfigDraft';

interface SampleConfig {
  auth: { username: string; password: string };
  allowlist: string[];
}

const baseConfig: SampleConfig = {
  auth: { username: 'admin', password: '' },
  allowlist: ['127.0.0.1'],
};

describe('useConfigDraft', () => {
  it('detects dirty state with normalized comparison and clears dirty when reverted', () => {
    const { result } = renderHook(({ source }) => useConfigDraft(source), {
      initialProps: { source: baseConfig },
    });

    expect(result.current.isDirty).toBe(false);
    expect(result.current.draft).toEqual(baseConfig);
    // Cloned draft does not share object references with source
    expect(result.current.draft).not.toBe(baseConfig);
    expect(result.current.draft.auth).not.toBe(baseConfig.auth);

    act(() => {
      result.current.setDraft((prev) => ({
        ...prev,
        auth: { ...prev.auth, username: 'admin_ops' },
      }));
    });
    expect(result.current.isDirty).toBe(true);

    // Reverting to the same values (even with different key order) clears isDirty
    act(() => {
      result.current.setDraft({
        allowlist: ['127.0.0.1'],
        auth: { password: '', username: 'admin' },
      });
    });
    expect(result.current.isDirty).toBe(false);
  });

  it('syncs incoming source updates when clean but preserves local edits when dirty', () => {
    const onSync = vi.fn();
    const { result, rerender } = renderHook(
      ({ source }) => useConfigDraft(source, { onSync }),
      { initialProps: { source: baseConfig } }
    );

    // Clean external update syncs into draft
    const updated1: SampleConfig = {
      auth: { username: 'server_user', password: '' },
      allowlist: ['10.0.0.1'],
    };
    rerender({ source: updated1 });
    expect(result.current.draft).toEqual(updated1);
    expect(result.current.isDirty).toBe(false);
    expect(onSync).toHaveBeenCalledWith(updated1);

    // Make draft dirty
    act(() => {
      result.current.setDraft((prev) => ({
        ...prev,
        auth: { ...prev.auth, username: 'local_edit' },
      }));
    });
    expect(result.current.isDirty).toBe(true);

    // Background refresh while dirty must NOT overwrite local edits
    const updated2: SampleConfig = {
      auth: { username: 'bg_refresh_user', password: '' },
      allowlist: ['192.168.1.1'],
    };
    rerender({ source: updated2 });
    expect(result.current.draft.auth.username).toBe('local_edit');
    expect(result.current.isDirty).toBe(true);

    // Discard reset restores latest source (updated2) and invokes onSync
    act(() => {
      result.current.reset();
    });
    expect(result.current.draft).toEqual(updated2);
    expect(result.current.isDirty).toBe(false);
    expect(onSync).toHaveBeenLastCalledWith(updated2);
  });

  it('resyncs draft on successful runSave (including masked responses) and keeps edits on failed save', async () => {
    const onSync = vi.fn();
    const { result, rerender } = renderHook(
      ({ source }) => useConfigDraft(source, { onSync }),
      { initialProps: { source: baseConfig } }
    );

    // Edit password (server masks password back to '' on save)
    act(() => {
      result.current.setDraft((prev) => ({
        ...prev,
        auth: { ...prev.auth, password: 'new-secret-password' },
      }));
    });
    expect(result.current.isDirty).toBe(true);

    // Failed save keeps local edits intact
    let saveError: unknown = null;
    await act(async () => {
      try {
        await result.current.runSave(async () => {
          throw new Error('network error');
        });
      } catch (err) {
        saveError = err;
      }
    });
    expect(saveError).toBeInstanceOf(Error);
    expect((saveError as Error).message).toBe('network error');
    expect(result.current.draft.auth.password).toBe('new-secret-password');
    expect(result.current.isDirty).toBe(true);

    // Successful save where server returns identical masked source resets draft cleanly
    await act(async () => {
      await result.current.runSave(async () => {
        // Server masks password back to '', so source stays equal to baseConfig
      });
    });
    expect(result.current.draft.auth.password).toBe('');
    expect(result.current.isDirty).toBe(false);
    expect(onSync).toHaveBeenCalledWith(baseConfig);

    // Successful save where parent updates source to a new server-normalized config
    act(() => {
      result.current.setDraft((prev) => ({
        ...prev,
        auth: { ...prev.auth, username: 'dirty_before_restore' },
      }));
    });
    expect(result.current.isDirty).toBe(true);

    const restored: SampleConfig = {
      auth: { username: 'restored_admin', password: '' },
      allowlist: ['172.16.0.0/12', 'emby'],
    };
    await act(async () => {
      await result.current.runSave(async () => {
        rerender({ source: restored });
      });
    });
    expect(result.current.draft).toEqual(restored);
    expect(result.current.isDirty).toBe(false);
    expect(onSync).toHaveBeenLastCalledWith(restored);
  });
});
