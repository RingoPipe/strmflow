import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MediaMigrateConfigEditor } from './MediaMigrateConfigEditor';
import { mediaCatalogApi } from '../../../api/mediaCatalog';

describe('MediaMigrateConfigEditor', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    vi.spyOn(mediaCatalogApi, 'listRules').mockResolvedValue([
      {
        id: 'rule-1',
        name: '动漫完结归档',
      } as never,
    ]);
  });

  it('loads rules and updates node config on selection and dry_run toggle', async () => {
    const onUpdateConfig = vi.fn();
    render(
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

    fireEvent.click(screen.getByRole('switch'));
    expect(onUpdateConfig).toHaveBeenCalledWith({ dry_run: true });
  });
});
