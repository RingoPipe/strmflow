import { describe, expect, it } from 'vitest';
import { makeDrive } from '../../../test/fixtures';
import { createDefaultOpenListConfig } from '../../../types/drives';
import {
  createDefaultImportForm,
  createDefaultNewDrive,
  createEditDriveState,
} from './driveTreeForms';

describe('driveTreeForms', () => {
  it('creates default new drive and import form values', () => {
    expect(createDefaultNewDrive()).toEqual({
      provider_type: 'google_drive',
      openlist_config: createDefaultOpenListConfig(),
      drive_id: '',
      account_id: '',
      watch_account_id: '',
      drive_name: '',
      remark: '',
      is_team_drive: true,
    });
    expect(createDefaultNewDrive('acc-1')).toMatchObject({ account_id: 'acc-1' });

    expect(createDefaultImportForm()).toEqual({
      sqlite_path: '',
      account_id: '',
    });
    expect(createDefaultImportForm('acc-2')).toEqual({
      sqlite_path: '',
      account_id: 'acc-2',
    });
  });

  it('normalizes edit drive state from DriveRecord', () => {
    const manual = makeDrive({
      drive_id: 'drv-1',
      account_id: 'acc-1',
      watch_account_id: 'acc-w',
      pool_id: 'pool-1',
      pull_concurrency_mode: 'manual',
      pull_concurrency: 8,
      pull_stream_cap: 16,
      drive_name: 'Movies',
      remark: 'note',
    });
    expect(createEditDriveState(manual)).toEqual({
      original: manual,
      provider_type: 'google_drive',
      openlist_config: createDefaultOpenListConfig(),
      account_id: 'acc-1',
      watch_account_id: 'acc-w',
      pool_id: 'pool-1',
      pull_concurrency_mode: 'manual',
      pull_concurrency: 8,
      pull_stream_cap: 16,
      drive_name: 'Movies',
      remark: 'note',
    });

    const fallback = makeDrive({
      watch_account_id: undefined,
      pool_id: undefined,
      pull_concurrency_mode: undefined,
      pull_concurrency: undefined,
      pull_stream_cap: undefined,
    });
    expect(createEditDriveState(fallback)).toMatchObject({
      watch_account_id: '',
      pool_id: '',
      pull_concurrency_mode: 'auto',
      pull_concurrency: 0,
      pull_stream_cap: 0,
    });
  });
});
