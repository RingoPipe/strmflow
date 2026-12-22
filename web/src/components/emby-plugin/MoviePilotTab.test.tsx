import { useState } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { MoviePilotConfig, MpTemplateParseResult } from '../../types/config';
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

    const { container, rerender } = render(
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

    const movieTextarea = screen.getByLabelText('电影重命名模板');
    const tvTextarea = screen.getByLabelText('剧集 / 动漫模板');
    expect(movieTextarea.tagName).toBe('TEXTAREA');
    expect(tvTextarea.tagName).toBe('TEXTAREA');
    expect(movieTextarea).toHaveAttribute('id');
    expect(tvTextarea).toHaveAttribute('id');

    const statusRegion = screen.getByRole('status');
    expect(statusRegion).toHaveAttribute('aria-live', 'polite');
    expect(statusRegion).toHaveAttribute('aria-atomic', 'true');
    expect(statusRegion).toBeEmptyDOMElement();

    const mediaKindGroup = screen.getByRole('group', { name: '测试媒体类型' });
    const episodeBtn = within(mediaKindGroup).getByRole('button', { name: '剧集' });
    const movieBtn = within(mediaKindGroup).getByRole('button', { name: '电影' });
    expect(episodeBtn).toHaveAttribute('aria-pressed', 'true');
    expect(movieBtn).toHaveAttribute('aria-pressed', 'false');

    await user.type(movieTextarea, 'M');
    expect(onChangeMpCfg).toHaveBeenCalledWith(
      expect.objectContaining({
        movie_rename_format: 'M',
      })
    );

    await user.type(tvTextarea, 'T');
    expect(onChangeMpCfg).toHaveBeenCalledWith(
      expect.objectContaining({
        tv_rename_format: 'T',
      })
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

    await user.click(movieBtn);
    expect(episodeBtn).toHaveAttribute('aria-pressed', 'false');
    expect(movieBtn).toHaveAttribute('aria-pressed', 'true');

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

    expect(screen.getByRole('status')).toBe(statusRegion);
    expect(within(statusRegion).getByText('剧集模板反解')).toBeInTheDocument();
    expect(within(statusRegion).getByText('制作组: 喵萌奶茶屋')).toBeInTheDocument();
    expect(within(statusRegion).getByText('语言: 简日双语')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('handles switches, host/api key inputs, clear-api-key toggle, sample path, and text-buffered timeout_seconds', async () => {
    const user = userEvent.setup();
    const onTestParse = vi.fn();
    const observed: MoviePilotConfig[] = [];

    function ControlledHarness() {
      const [cfg, setCfg] = useState<MoviePilotConfig>({
        ...BASE_MP,
        host: 'http://127.0.0.1:3000',
        enable_recognize_fallback: true,
        timeout_seconds: 3,
      });
      return (
        <MoviePilotTab
          mpCfg={cfg}
          testingMp={false}
          syncingMp={false}
          testingParse={false}
          parseResult={null}
          onChangeMpCfg={(next) => {
            observed.push(next);
            setCfg(next);
          }}
          onTestConnection={vi.fn()}
          onSyncTemplates={vi.fn()}
          onTestParse={onTestParse}
        />
      );
    }

    const { container } = render(<ControlledHarness />);

    // Edit sample filename and trigger parse
    const sampleInput = screen.getByLabelText('测试文件名');
    await user.clear(sampleInput);
    await user.type(sampleInput, 'Dune (2024) 1080p.Moozzi2');
    await user.click(screen.getByRole('button', { name: /测试解析/ }));
    expect(onTestParse).toHaveBeenCalledWith('Dune (2024) 1080p.Moozzi2', 'episode');

    // Toggle MP enabled switch
    const enableSwitch = screen.getByRole('switch', { name: '启用 MP 联动' });
    expect(enableSwitch).toHaveAttribute('aria-checked', 'false');
    await user.click(enableSwitch);
    expect(enableSwitch).toHaveAttribute('aria-checked', 'true');

    // Edit host URL
    const hostInput = screen.getByLabelText('服务地址');
    await user.clear(hostInput);
    await user.type(hostInput, 'https://mp.lan:3000');
    expect(hostInput).toHaveValue('https://mp.lan:3000');

    // Toggle clear_api_key on, verify pending state, then cancel by typing a new key
    const clearKeyBtn = screen.getByRole('button', { name: '清空密钥' });
    expect(clearKeyBtn).toHaveAttribute('aria-pressed', 'false');
    await user.click(clearKeyBtn);
    const pendingClearBtn = screen.getByRole('button', { name: '保存时清空' });
    expect(pendingClearBtn).toHaveAttribute('aria-pressed', 'true');
    expect(pendingClearBtn.className).toContain('max-lg:min-h-[44px]');
    expect(pendingClearBtn.className).toContain('focus-visible:outline-focus-ring-danger');
    expect(observed[observed.length - 1]).toMatchObject({
      api_key: '',
      clear_api_key: true,
    });

    const apiKeyInput = screen.getByLabelText('API Key');
    await user.type(apiKeyInput, 'new-token');
    expect(screen.getByRole('button', { name: '清空密钥' })).toHaveAttribute(
      'aria-pressed',
      'false'
    );
    expect(observed[observed.length - 1]).toMatchObject({
      api_key: 'new-token',
      clear_api_key: false,
    });

    // Clear timeout_seconds completely without snapping back, then type 8
    const timeoutInput = screen.getByLabelText('兜底超时 (秒)');
    expect(timeoutInput).toHaveValue('3');
    await user.clear(timeoutInput);
    expect(timeoutInput).toHaveValue('');
    await user.type(timeoutInput, '8');
    expect(timeoutInput).toHaveValue('8');
    expect(observed[observed.length - 1].timeout_seconds).toBe(8);

    // Out-of-range value clamps on blur to 15
    await user.clear(timeoutInput);
    await user.type(timeoutInput, '99');
    expect(timeoutInput).toHaveValue('99');
    await user.tab();
    expect(timeoutInput).toHaveValue('15');
    expect(observed[observed.length - 1].timeout_seconds).toBe(15);

    // Empty value on blur restores last committed timeout_seconds
    await user.clear(timeoutInput);
    await user.tab();
    expect(timeoutInput).toHaveValue('15');

    // Toggle recognize fallback off hides timeout input
    const fallbackSwitch = screen.getByRole('switch', { name: '入库识别兜底' });
    await user.click(fallbackSwitch);
    expect(screen.queryByLabelText('兜底超时 (秒)')).not.toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders loading spinner states, fallback parse labels, and clamps low or unchanged timeout values', async () => {
    const user = userEvent.setup();
    const onChangeMpCfg = vi.fn();

    const fallbackResult: MpTemplateParseResult = {
      matched_by: 'custom_rule',
      title: '',
      year: '',
      season_episode: '',
      quality: '',
      media_specs: '',
      specs: {
        resolution: '',
        source: '',
        video_codec: '',
        hdr_range: '',
        bit_depth: '',
        audio_codec: '',
        release_group: '',
        language: '',
      },
    };

    const { container } = render(
      <MoviePilotTab
        mpCfg={{
          ...BASE_MP,
          host: 'http://127.0.0.1:3000',
          enable_recognize_fallback: true,
          timeout_seconds: 3,
        }}
        testingMp={true}
        syncingMp={true}
        testingParse={true}
        parseResult={fallbackResult}
        onChangeMpCfg={onChangeMpCfg}
        onTestConnection={vi.fn()}
        onSyncTemplates={vi.fn()}
        onTestParse={vi.fn()}
      />
    );

    const parseBtn = screen.getByRole('button', { name: /测试解析/ });
    const connBtn = screen.getByRole('button', { name: /测试连接/ });
    const syncBtn = screen.getByRole('button', { name: /一键同步模板/ });
    expect(parseBtn).toBeDisabled();
    expect(connBtn).toBeDisabled();
    expect(syncBtn).toBeDisabled();
    expect(container.querySelectorAll('.animate-spin')).toHaveLength(3);

    const statusRegion = screen.getByRole('status');
    expect(within(statusRegion).getByText('custom_rule')).toBeInTheDocument();
    expect(within(statusRegion).getByText('质量: 未命中')).toBeInTheDocument();
    expect(within(statusRegion).getByText('规格: 无')).toBeInTheDocument();
    expect(within(statusRegion).getByText('制作组: 未命中')).toBeInTheDocument();
    expect(within(statusRegion).getByText('语言: 未命中')).toBeInTheDocument();
    expect(within(statusRegion).queryByText(/季集:/)).not.toBeInTheDocument();
    expect(within(statusRegion).queryByText(/年份:/)).not.toBeInTheDocument();

    // Non-numeric timeout input is ignored on change and restored on blur.
    const timeoutInput = screen.getByLabelText('兜底超时 (秒)');
    await user.clear(timeoutInput);
    await user.type(timeoutInput, 'abc');
    expect(onChangeMpCfg).not.toHaveBeenCalled();
    await user.tab();
    expect(timeoutInput).toHaveValue('3');
    expect(onChangeMpCfg).not.toHaveBeenCalled();

    // Zero clamps to 1 on blur.
    await user.clear(timeoutInput);
    await user.type(timeoutInput, '0');
    await user.tab();
    expect(timeoutInput).toHaveValue('1');
    expect(onChangeMpCfg).toHaveBeenCalledWith(expect.objectContaining({ timeout_seconds: 1 }));
  });
});
