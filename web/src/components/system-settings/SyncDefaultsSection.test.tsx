import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import type { StrmDefaultsConfig } from '../../types/config';
import { DEFAULT_STRM_DEFS } from './systemSettingsTypes';
import { SyncDefaultsSection } from './SyncDefaultsSection';

describe('SyncDefaultsSection', () => {
  it('patches all default sync rule fields and handles empty min video size fallback', async () => {
    const user = userEvent.setup();
    let latest: StrmDefaultsConfig = { ...DEFAULT_STRM_DEFS };

    function Harness() {
      const [defs, setDefs] = useState<StrmDefaultsConfig>(latest);
      latest = defs;
      return (
        <SyncDefaultsSection
          defs={defs}
          onPatchDefs={(patch) => setDefs((prev) => ({ ...prev, ...patch }))}
        />
      );
    }

    const { container } = render(<Harness />);

    const rootInput = screen.getByLabelText('默认输出根目录');
    await user.clear(rootInput);
    await user.type(rootInput, '/media/strm');

    await user.selectOptions(screen.getByLabelText('默认 STRM 模式'), 'local');
    await user.selectOptions(screen.getByLabelText('默认直链协议'), 'fastemby_redia');

    const baseUrlInput = screen.getByLabelText('默认直链 Base URL');
    await user.clear(baseUrlInput);
    await user.type(baseUrlInput, 'http://127.0.0.1:8090');

    const strmExts = screen.getByLabelText('默认视频扩展名');
    await user.clear(strmExts);
    await user.type(strmExts, '.mkv;.mp4');

    const metaExts = screen.getByLabelText('默认元数据扩展名');
    await user.clear(metaExts);
    await user.type(metaExts, '.nfo;.srt');

    const excludeInput = screen.getByLabelText('默认排除关键词');
    await user.clear(excludeInput);
    await user.type(excludeInput, 'sample;demo');

    const minSizeInput = screen.getByLabelText('默认最小体积 (MB)');
    await user.clear(minSizeInput);
    expect(latest.default_min_video_size_mb).toBe(0);
    await user.type(minSizeInput, '25');

    await user.selectOptions(screen.getByLabelText('自动迁移同名元数据策略'), 'keep_newer');
    const ttlInput = screen.getByLabelText('跨盘暂存保留时长 (分钟)');
    await user.clear(ttlInput);
    await user.type(ttlInput, '30');

    expect(latest).toMatchObject({
      default_strm_output_root: '/media/strm',
      default_strm_mode: 'local',
      default_cloud_link_type: 'fastemby_redia',
      default_cloud_base_url: 'http://127.0.0.1:8090',
      default_strm_exts: '.mkv;.mp4',
      default_meta_exts: '.nfo;.srt',
      default_exclude_keywords: 'sample;demo',
      default_min_video_size_mb: 25,
      cross_task_move_conflict_policy: 'keep_newer',
      cross_drive_stash_ttl_minutes: 30,
    });

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
