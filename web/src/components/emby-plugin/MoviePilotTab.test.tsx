import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { MoviePilotConfig, MpTemplateParseResult } from '../../types';
import { MoviePilotTab } from './MoviePilotTab';

const BASE_MP: MoviePilotConfig = {
  enabled: false,
  host: '',
  api_key: '',
  movie_rename_format: '',
  tv_rename_format: '',
  enable_recognize_fallback: false,
  timeout_seconds: 3,
};

describe('MoviePilotTab', () => {
  it('applies presets, triggers parse preview, and exposes optional MP connection actions', async () => {
    const user = userEvent.setup();
    const onChangeMpCfg = vi.fn();
    const onTestConnection = vi.fn();
    const onSyncTemplates = vi.fn();
    const onTestParse = vi.fn();

    const sampleResult: MpTemplateParseResult = {
      matched_by: 'tv_template',
      title: '药屋少女的呢喃',
      year: '2023',
      season_episode: 'S01E59',
      quality: '1080p',
      media_specs: '1080p',
      specs: {
        resolution: '1080p',
        source: '',
        video_codec: '',
        hdr_range: '',
        bit_depth: '',
        audio_codec: '',
        release_group: '喵萌奶茶屋',
        language: '简日双语',
      },
    };

    const { rerender } = render(
      <MoviePilotTab
        mpCfg={{ ...BASE_MP, host: 'http://127.0.0.1:3000', enabled: true }}
        testingMp={false}
        syncingMp={false}
        testingParse={false}
        parseResult={null}
        onChangeMpCfg={onChangeMpCfg}
        onTestConnection={onTestConnection}
        onSyncTemplates={onSyncTemplates}
        onTestParse={onTestParse}
      />
    );

    await user.click(screen.getByRole('button', { name: /点号风格示例/ }));
    expect(onChangeMpCfg).toHaveBeenCalledWith(
      expect.objectContaining({
        movie_rename_format: expect.stringContaining('{{videoFormat}}'),
        tv_rename_format: expect.stringContaining('{{season_episode}}'),
      })
    );

    await user.click(screen.getByRole('button', { name: 'MP 默认示例' }));
    expect(onChangeMpCfg).toHaveBeenCalledWith(
      expect.objectContaining({
        movie_rename_format: expect.stringContaining('{{part}}'),
      })
    );

    await user.click(screen.getByRole('button', { name: '电影' }));
    await user.click(screen.getByRole('button', { name: /测试解析/ }));
    expect(onTestParse).toHaveBeenCalledWith(expect.stringContaining('药屋少女的呢喃'), 'movie');

    await user.click(screen.getByRole('button', { name: /测试连接/ }));
    expect(onTestConnection).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: /一键同步模板/ }));
    expect(onSyncTemplates).toHaveBeenCalledTimes(1);

    rerender(
      <MoviePilotTab
        mpCfg={{
          ...BASE_MP,
          host: 'http://127.0.0.1:3000',
          enabled: true,
          enable_recognize_fallback: true,
        }}
        testingMp={false}
        syncingMp={false}
        testingParse={false}
        parseResult={sampleResult}
        onChangeMpCfg={onChangeMpCfg}
        onTestConnection={onTestConnection}
        onSyncTemplates={onSyncTemplates}
        onTestParse={onTestParse}
      />
    );

    expect(screen.getByText('剧集模板反解')).toBeInTheDocument();
    expect(screen.getByText('制作组: 喵萌奶茶屋')).toBeInTheDocument();
    expect(screen.getByText('语言: 简日双语')).toBeInTheDocument();
  });
});
