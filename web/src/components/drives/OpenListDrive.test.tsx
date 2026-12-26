import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { drivesApi } from '../../api/drives';
import { makeDrive, makeTask } from '../../test/fixtures';
import {
  createDefaultOpenListConfig,
  isOpenListDrive,
  parseOpenListConfig,
} from '../../types/drives';
import { switchTaskDrive } from '../tasks/dirs/taskDirsHelpers';
import { AddDriveFormFields } from './add-drive/AddDriveFormFields';
import { validateAddDriveDraft } from './add-drive/addDriveForm';
import { createDefaultNewDrive } from './drive-tree/driveTreeForms';
import { getDriveTypeLabel, resolveDriveCarrierMeta } from './list/driveListHelpers';
import { DriveRowActionButtons } from './list/DriveRowActions';

describe('OpenList drive UI support', () => {
  it('validates OpenList add-drive drafts without requiring a Google account', () => {
    const draft = {
      ...createDefaultNewDrive(''),
      provider_type: 'open_list' as const,
      drive_name: '115-OpenList',
      openlist_config: {
        ...createDefaultOpenListConfig(),
        host: 'http://127.0.0.1:5244',
      },
    };
    const errs = validateAddDriveDraft(draft);
    expect(errs.account_id).toBeUndefined();
    expect(errs.openlist_host).toBeUndefined();
    expect(errs.drive_name).toBeUndefined();

    const badHost = validateAddDriveDraft({
      ...draft,
      openlist_config: { ...draft.openlist_config, host: 'not-a-url' },
    });
    expect(badHost.openlist_host).toContain('http://');
  });

  it('renders OpenList fields and triggers POST /drives/test-source when testing connection', async () => {
    const user = userEvent.setup();
    const testSpy = vi.spyOn(drivesApi, 'testSource').mockResolvedValueOnce({
      ok: true,
      provider_type: 'open_list',
      version: 'v3.40.0',
      root_path: '/Movies',
      sample_entries: 12,
      message: '连接成功',
    });

    const draft = {
      ...createDefaultNewDrive(''),
      provider_type: 'open_list' as const,
      drive_name: 'My OpenList',
      openlist_config: {
        ...createDefaultOpenListConfig(),
        host: 'http://127.0.0.1:5244',
        root_path: '/Movies',
      },
    };

    render(
      <AddDriveFormFields
        accounts={[]}
        newDrive={draft}
        fieldErrors={{}}
        onChange={vi.fn()}
        onValidatedFieldChange={vi.fn()}
      />
    );

    expect(screen.getByText('OpenList 服务地址')).toBeInTheDocument();
    expect(screen.queryByText('授权账号')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /测试 OpenList 连接/ }));
    expect(testSpy).toHaveBeenCalledWith({
      provider_type: 'open_list',
      provider_config_json: JSON.stringify(draft.openlist_config),
      drive_id: undefined,
    });
    expect(await screen.findByText(/连接成功/)).toBeInTheDocument();
    testSpy.mockRestore();
  });

  it('resolves OpenList badge, carrier meta, and hides Google-only row actions', async () => {
    const user = userEvent.setup();
    const olDrive = makeDrive({
      drive_id: 'ol-1',
      drive_name: 'OpenList Media',
      account_id: '',
      is_team_drive: false,
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({
        host: 'http://192.168.1.10:5244',
        root_path: '/Media',
        qps_limit: 4,
      }),
    });

    expect(isOpenListDrive(olDrive)).toBe(true);
    expect(parseOpenListConfig(olDrive.provider_config_json).root_path).toBe('/Media');
    expect(getDriveTypeLabel(olDrive.is_team_drive, olDrive.provider_type)).toBe('OpenList');

    const meta = resolveDriveCarrierMeta(olDrive, [], []);
    expect(meta.accountName).toBe('http://192.168.1.10:5244');
    expect(meta.carrierBadge?.label).toContain('/Media');
    expect(meta.carrierBadge?.label).toContain('4 QPS');

    render(
      <DriveRowActionButtons
        row={{
          drive: olDrive,
          hasWatch: false,
          isBusy: false,
          busyLabel: '',
          progress: { hasTotal: false, percent: null },
          carrierMeta: meta,
        }}
        actions={{
          onFullTreePull: vi.fn(),
          onIncrementalSync: vi.fn(),
          onToggleWatch: vi.fn(),
          onBrowse: vi.fn(),
          onLoadDuplicates: vi.fn(),
          onEditDrive: vi.fn(),
          onDeleteDrive: vi.fn(),
          onControlJob: vi.fn(),
        }}
      />
    );

    await user.click(screen.getByRole('button', { name: '更多网盘操作：OpenList Media' }));
    expect(await screen.findByText('浏览目录树')).toBeInTheDocument();
    expect(screen.getByText('编辑网盘')).toBeInTheDocument();
    expect(screen.queryByText('增量同步')).not.toBeInTheDocument();
    expect(screen.queryByText(/Push 监听/)).not.toBeInTheDocument();
    expect(screen.queryByText('重名检测与整合')).not.toBeInTheDocument();
  });

  it('defaults task link type to alist and prefills cloud_base_url when selecting an OpenList drive', () => {
    const olDrive = makeDrive({
      drive_id: 'ol-task-1',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({ host: 'http://127.0.0.1:5244', root_path: '/Media' }),
    });
    const baseTask = makeTask({ drive_id: '', cloud_base_url: '', cloud_link_type: 'cd2' });
    const next = switchTaskDrive(baseTask, olDrive.drive_id, olDrive);
    expect(next.drive_id).toBe('ol-task-1');
    expect(next.strm_mode).toBe('cloud');
    expect(next.cloud_link_type).toBe('alist');
    expect(next.cloud_base_url).toBe('http://127.0.0.1:5244');
  });
});
