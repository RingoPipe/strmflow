import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mediaCatalogApi } from '../../../api/mediaCatalog';
import type { MediaMigrationRule } from '../../../types/mediaCatalog';
import { MediaMigrateConfigEditor } from './MediaMigrateConfigEditor';

function makeMigrationRule(overrides: Partial<MediaMigrationRule> = {}): MediaMigrationRule {
  return {
    id: 'rule-1',
    name: '动漫完结归档',
    enabled: true,
    src_task_id: 'task-src',
    dst_task_id: 'task-dst',
    dst_subpath: '',
    granularity: 'season',
    completion_scope: 'season_ended',
    version_policy: 'all_versions',
    preferred_groups: [],
    quiet_days: 7,
    conflict_policy: 'skip',
    refresh_emby: true,
    refresh_rclone: false,
    execution_mode: 'auto',
    cron_expr: '0 4 * * *',
    last_summary: '',
    ...overrides,
  };
}

describe('MediaMigrateConfigEditor', () => {
  afterEach(() => {
    vi.clearAllMocks();
  });

  it('loads rules, updates config on selection and dry_run toggle, and passes axe audit', async () => {
    const listRulesSpy = vi
      .spyOn(mediaCatalogApi, 'listRules')
      .mockResolvedValue([makeMigrationRule()]);
    const onUpdateConfig = vi.fn();

    try {
      const { container } = render(
        <MediaMigrateConfigEditor
          selectedNode={{
            id: 'n1',
            kind: 'media_migrate',
            label: '媒体自动归档',
            x: 0,
            y: 0,
            config: { rule_id: '', dry_run: false },
            on_error: 'stop',
          }}
          onUpdateConfig={onUpdateConfig}
        />
      );

      expect(await screen.findByText('动漫完结归档')).toBeInTheDocument();
      fireEvent.change(screen.getByRole('combobox'), { target: { value: 'rule-1' } });
      expect(onUpdateConfig).toHaveBeenCalledWith({ rule_id: 'rule-1' });

      const dryRunSwitch = screen.getByRole('switch', { name: '仅模拟演练（Dry Run）' });
      fireEvent.click(dryRunSwitch);
      expect(onUpdateConfig).toHaveBeenCalledWith({ dry_run: true });

      const axeResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(axeResults.violations).toEqual([]);
    } finally {
      listRulesSpy.mockRestore();
    }
  });

  it('falls back to an empty rule list when loading rules fails', async () => {
    const listRulesSpy = vi
      .spyOn(mediaCatalogApi, 'listRules')
      .mockRejectedValue(new Error('network error'));

    try {
      render(
        <MediaMigrateConfigEditor
          selectedNode={{
            id: 'n2',
            kind: 'media_migrate',
            label: '媒体自动归档',
            x: 0,
            y: 0,
            config: {},
            on_error: 'stop',
          }}
          onUpdateConfig={vi.fn()}
        />
      );

      await waitFor(() => {
        expect(listRulesSpy).toHaveBeenCalledTimes(1);
      });
      expect(screen.getAllByRole('option')).toHaveLength(1);
      expect(screen.getByRole('option', { name: '请选择自动归档规则...' })).toBeInTheDocument();
    } finally {
      listRulesSpy.mockRestore();
    }
  });
});
