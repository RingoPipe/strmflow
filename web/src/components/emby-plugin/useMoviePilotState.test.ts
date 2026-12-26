import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
import { getToasts, resetToastStore } from '../../stores/toastStore';
import { makeConfig } from '../../test/fixtures';
import type { AppConfig, MpTemplateParseResult } from '../../types/config';
import { useMoviePilotState } from './useMoviePilotState';

describe('useMoviePilotState', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    resetToastStore();
  });

  it('normalizes missing moviepilot config with defaults and supports save/test/parse flows', async () => {
    const config = makeConfig({ moviepilot: undefined });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    vi.spyOn(integrationsApi, 'testMoviePilot').mockResolvedValue({
      connected: true,
      message: 'MoviePilot v2 连接正常',
      movie_rename_format: '',
      tv_rename_format: '',
    });
    const parseResp: MpTemplateParseResult = {
      matched_by: 'movie_template',
      title: 'Dune',
      year: '2024',
      season_episode: '',
      quality: '4K',
      media_specs: 'HDR',
      specs: {
        resolution: '2160p',
        source: '',
        video_codec: '',
        hdr_range: 'HDR',
        bit_depth: '',
        audio_codec: '',
        release_group: 'GroupA',
        language: '中字',
      },
    };
    vi.spyOn(integrationsApi, 'testMoviePilotParse').mockResolvedValue(parseResp);

    const { result } = renderHook(() => useMoviePilotState({ config, onSaveConfig }));

    expect(result.current.mpCfg).toEqual({
      enabled: false,
      host: '',
      api_key: '',
      movie_rename_format: '',
      tv_rename_format: '',
      enable_recognize_fallback: false,
      timeout_seconds: 3,
    });

    await act(async () => {
      await result.current.testMpConnection();
      await result.current.testMpParse('Dune.2024.4K.strm', 'movie');
      await result.current.saveMpConfig();
    });

    expect(result.current.parseResult).toEqual(parseResp);
    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    expect(getToasts()).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ type: 'success', text: 'MoviePilot v2 连接正常' }),
        expect.objectContaining({ type: 'success', text: '识别模板与 MoviePilot 配置已保存' }),
      ])
    );
  });

  it('merges synced templates selectively and skips draft mutation when sync returns empty templates', async () => {
    const config = makeConfig({
      moviepilot: {
        enabled: true,
        host: 'http://mp.lan:3000',
        api_key: '',
        movie_rename_format: 'existing-movie',
        tv_rename_format: 'existing-tv',
        enable_recognize_fallback: false,
        timeout_seconds: 3,
      },
    });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    vi.spyOn(integrationsApi, 'syncMoviePilotTemplates')
      .mockResolvedValueOnce({
        connected: true,
        message: '无新模板',
        movie_rename_format: '',
        tv_rename_format: '',
      })
      .mockResolvedValueOnce({
        connected: true,
        message: '仅同步剧集模板',
        movie_rename_format: '',
        tv_rename_format: 'synced-tv-format',
      });

    const { result } = renderHook(() => useMoviePilotState({ config, onSaveConfig }));

    // Empty templates leave draft clean
    await act(async () => {
      await result.current.syncMpTemplates();
    });
    expect(result.current.isMpDirty).toBe(false);
    expect(result.current.mpCfg.movie_rename_format).toBe('existing-movie');
    expect(result.current.mpCfg.tv_rename_format).toBe('existing-tv');

    // Only TV template returned preserves existing movie template
    await act(async () => {
      await result.current.syncMpTemplates();
    });
    expect(result.current.isMpDirty).toBe(true);
    expect(result.current.mpCfg.movie_rename_format).toBe('existing-movie');
    expect(result.current.mpCfg.tv_rename_format).toBe('synced-tv-format');
  });

  it('rejects invalid host URLs on save and clamps timeout_seconds to [1, 15]', async () => {
    const config = makeConfig({
      moviepilot: {
        enabled: true,
        host: 'ftp://invalid.lan',
        api_key: '',
        movie_rename_format: '',
        tv_rename_format: '',
        enable_recognize_fallback: false,
        timeout_seconds: 99,
      },
    });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});
    const { result } = renderHook(() => useMoviePilotState({ config, onSaveConfig }));

    await act(async () => {
      await result.current.saveMpConfig();
    });
    expect(onSaveConfig).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: 'MoviePilot 服务地址需为有效的 http:// 或 https:// URL',
      })
    );

    resetToastStore();
    act(() => {
      result.current.setMpCfg((prev) => ({
        ...prev,
        host: 'https://mp.example.com:3000',
        timeout_seconds: 42,
      }));
    });
    await act(async () => {
      await result.current.saveMpConfig();
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    const saved = onSaveConfig.mock.calls[0][0];
    expect(saved.moviepilot?.timeout_seconds).toBe(15);
  });
});
