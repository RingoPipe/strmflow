import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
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
import {
  buildUpdateDrivePayload,
  isEditDriveDirty,
  reconcileEditDriveFieldErrors,
  validateEditDriveDraft,
  type EditDriveDraft,
} from './edit-drive/editDriveForm';
import { getDriveTypeLabel, resolveDriveCarrierMeta } from './list/driveListHelpers';
import { DriveListRow, DriveMobileCard } from './list/DriveListRow';
import { DriveRowActionButtons } from './list/DriveRowActions';
import { OpenListConfigFields } from './OpenListConfigFields';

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

  it('defaults task link type to alist, disables incremental polling, and prefills cloud_base_url when selecting an OpenList drive', () => {
    const olDrive = makeDrive({
      drive_id: 'ol-task-1',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({ host: 'http://127.0.0.1:5244', root_path: '/Media' }),
    });
    const baseTask = makeTask({
      drive_id: '',
      cloud_base_url: '',
      cloud_link_type: 'cd2',
      poll_interval_seconds: 300,
      realtime_webhook_enabled: true,
    });
    const next = switchTaskDrive(baseTask, olDrive.drive_id, olDrive);
    expect(next.drive_id).toBe('ol-task-1');
    expect(next.strm_mode).toBe('cloud');
    expect(next.cloud_link_type).toBe('alist');
    expect(next.cloud_base_url).toBe('http://127.0.0.1:5244');
    expect(next.poll_interval_seconds).toBe(0);
    expect(next.realtime_webhook_enabled).toBe(false);
  });

  it('updates OpenListConfigFields inputs, switch, edit placeholders, and handles testSource errors', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const testSpy = vi
      .spyOn(drivesApi, 'testSource')
      .mockRejectedValueOnce(new Error('401 Unauthorized'));

    const config = {
      ...createDefaultOpenListConfig(),
      host: 'http://127.0.0.1:5244',
      token: '***',
      root_path: '/Movies',
      password: '',
      qps_limit: 5,
      prune_unchanged_dirs: true,
    };

    render(
      <OpenListConfigFields config={config} driveIdForTest="ol-edit-1" isEdit onChange={onChange} />
    );

    expect(screen.getByPlaceholderText('***（不修改）')).toBeInTheDocument();
    expect(screen.getByPlaceholderText('留空或保持 *** 表示不修改')).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/OpenList 服务地址/, { selector: 'input' }), {
      target: { value: 'https://alist.example.com' },
    });
    expect(onChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ host: 'https://alist.example.com' })
    );

    fireEvent.change(screen.getByLabelText(/API Token/, { selector: 'input' }), {
      target: { value: 'new-token' },
    });
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ token: 'new-token' }));

    fireEvent.change(screen.getByLabelText(/浏览根目录/, { selector: 'input' }), {
      target: { value: '/TV' },
    });
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ root_path: '/TV' }));

    fireEvent.change(screen.getByLabelText(/目录访问密码/, { selector: 'input' }), {
      target: { value: 'dir-pass' },
    });
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ password: 'dir-pass' }));

    const qpsInput = screen.getByLabelText(/请求限速/, { selector: 'input' });
    expect(qpsInput).toHaveAttribute('max', '20');
    fireEvent.change(qpsInput, { target: { value: '8.5' } });
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ qps_limit: 8.5 }));
    fireEvent.change(qpsInput, { target: { value: '' } });
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ qps_limit: 1 }));

    const switches = screen.getAllByRole('switch');
    await user.click(switches[0]);
    expect(onChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ prune_unchanged_dirs: false })
    );
    await user.click(switches[1]);
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ force_refresh: true }));

    await user.click(screen.getByRole('button', { name: /测试 OpenList 连接/ }));
    expect(await screen.findByText('401 Unauthorized')).toBeInTheDocument();
    testSpy.mockRestore();
  });

  it('validates, reconciles, detects dirty state, and builds update payloads for OpenList edit drafts', () => {
    const originalCfg = {
      ...createDefaultOpenListConfig(),
      host: 'http://127.0.0.1:5244',
      root_path: '/Media',
    };
    const original = makeDrive({
      drive_id: 'ol-edit-2',
      drive_name: 'OpenList Movies',
      remark: 'initial',
      account_id: '',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify(originalCfg),
    });
    const baseDraft: EditDriveDraft = {
      account_id: '',
      watch_account_id: '',
      pool_id: '',
      pull_concurrency_mode: 'auto',
      pull_concurrency: 0,
      pull_stream_cap: 0,
      drive_name: original.drive_name,
      remark: original.remark,
      provider_type: 'open_list',
      openlist_config: originalCfg,
      original,
    };

    expect(isEditDriveDirty(null)).toBe(false);
    expect(isEditDriveDirty(baseDraft)).toBe(false);
    // Backend serde_json serializes floats as 1.0/5.0 while JS uses 1/5.
    expect(
      isEditDriveDirty({
        ...baseDraft,
        original: {
          ...original,
          provider_config_json: JSON.stringify(originalCfg).replace(
            '"qps_limit":1',
            '"qps_limit":1.0'
          ),
        },
      })
    ).toBe(false);
    expect(
      isEditDriveDirty({
        ...baseDraft,
        openlist_config: { ...originalCfg, root_path: '/Shows' },
      })
    ).toBe(true);

    expect(validateEditDriveDraft(baseDraft)).toEqual({});
    expect(
      validateEditDriveDraft({
        ...baseDraft,
        drive_name: '  ',
        openlist_config: { ...originalCfg, host: '' },
      })
    ).toEqual({
      openlist_host: '请填写 OpenList 服务地址',
      drive_name: '请填写网盘名称',
    });
    expect(
      validateEditDriveDraft({
        ...baseDraft,
        openlist_config: { ...originalCfg, host: 'ftp://invalid' },
      }).openlist_host
    ).toContain('http://');

    const withEmptyHostErr = reconcileEditDriveFieldErrors({}, baseDraft, {
      ...baseDraft,
      openlist_config: { ...originalCfg, host: '' },
    });
    expect(withEmptyHostErr.openlist_host).toBe('请填写 OpenList 服务地址');

    const withBadSchemeErr = reconcileEditDriveFieldErrors(
      withEmptyHostErr,
      { ...baseDraft, openlist_config: { ...originalCfg, host: '' } },
      { ...baseDraft, openlist_config: { ...originalCfg, host: 'bad-host' } }
    );
    expect(withBadSchemeErr.openlist_host).toContain('http://');

    const clearedHostErr = reconcileEditDriveFieldErrors(
      withBadSchemeErr,
      { ...baseDraft, openlist_config: { ...originalCfg, host: 'bad-host' } },
      baseDraft
    );
    expect(clearedHostErr.openlist_host).toBeUndefined();

    const payload = buildUpdateDrivePayload({
      ...baseDraft,
      drive_name: '  Updated OpenList  ',
      remark: '  note  ',
    });
    expect(payload).toEqual({
      drive_name: 'Updated OpenList',
      remark: 'note',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify(originalCfg),
    });
  });

  it('renders OpenList DriveMobileCard and DriveListRow without Google cursor token', async () => {
    const user = userEvent.setup();
    const onEditDrive = vi.fn();
    const olDrive = makeDrive({
      drive_id: 'ol-row-1',
      drive_name: 'OpenList 115',
      remark: '115 mount',
      account_id: '',
      is_team_drive: false,
      total_nodes: 321,
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({
        host: 'http://192.168.1.20:5244',
        root_path: '/115',
        qps_limit: 3,
      }),
    });
    const meta = resolveDriveCarrierMeta(olDrive, [], []);
    const row = {
      drive: olDrive,
      hasWatch: false,
      isBusy: false,
      busyLabel: '',
      progress: { hasTotal: false, percent: null },
      carrierMeta: meta,
    };
    const actions = {
      onFullTreePull: vi.fn(),
      onIncrementalSync: vi.fn(),
      onToggleWatch: vi.fn(),
      onBrowse: vi.fn(),
      onLoadDuplicates: vi.fn(),
      onEditDrive,
      onDeleteDrive: vi.fn(),
      onControlJob: vi.fn(),
    };

    render(
      <>
        <DriveMobileCard row={row} jobsFetchedAt={0} actions={actions} />
        <table>
          <tbody>
            <DriveListRow row={row} jobsFetchedAt={0} actions={actions} />
          </tbody>
        </table>
      </>
    );

    expect(screen.getAllByText('OpenList').length).toBeGreaterThanOrEqual(2);
    expect(screen.getAllByText('OpenList 轮询/手动').length).toBeGreaterThanOrEqual(2);
    expect(screen.queryByText(/游标/)).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '备注：115 mount' }));
    expect(onEditDrive).toHaveBeenCalledWith(olDrive);
  });

  it('handles OpenList empty version fallback, empty host/root_path carrier fallback, and Google account_id reconciliation', async () => {
    const user = userEvent.setup();
    const testSpy = vi.spyOn(drivesApi, 'testSource').mockResolvedValueOnce({
      ok: true,
      provider_type: 'open_list',
      version: '',
      root_path: '/',
      sample_entries: 0,
      message: '已连通',
    });

    render(
      <OpenListConfigFields
        config={{ ...createDefaultOpenListConfig(), host: 'http://127.0.0.1:5244' }}
        onChange={vi.fn()}
      />
    );

    await user.click(screen.getByRole('button', { name: /测试 OpenList 连接/ }));
    expect(await screen.findByText('已连通（版本 未知，抽样 0 项）')).toBeInTheDocument();
    testSpy.mockRestore();

    const emptyOlDrive = makeDrive({
      drive_id: 'ol-empty',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({ host: '', root_path: '' }),
    });
    const meta = resolveDriveCarrierMeta(emptyOlDrive, [], []);
    expect(meta.accountName).toBe('OpenList 未配置地址');
    expect(meta.carrierBadge?.label).toContain('根目录 /');

    const googleDrive = makeDrive({ drive_id: 'drv-g', account_id: 'acc-1' });
    const googleDraft: EditDriveDraft = {
      original: googleDrive,
      provider_type: 'google_drive',
      openlist_config: createDefaultOpenListConfig(),
      account_id: 'acc-1',
      watch_account_id: '',
      pool_id: '',
      pull_concurrency_mode: 'auto',
      pull_concurrency: 0,
      pull_stream_cap: 0,
      drive_name: 'Google Drive',
      remark: '',
    };
    expect(validateEditDriveDraft({ ...googleDraft, account_id: '' })).toEqual({
      account_id: '请选择所属授权账号',
    });
    const withAccErr = reconcileEditDriveFieldErrors({}, googleDraft, {
      ...googleDraft,
      account_id: '',
    });
    expect(withAccErr.account_id).toBe('请选择所属授权账号');
    const clearedAccErr = reconcileEditDriveFieldErrors(
      withAccErr,
      { ...googleDraft, account_id: '' },
      googleDraft
    );
    expect(clearedAccErr.account_id).toBeUndefined();
  });

  it('deduplicates rapid testSource clicks, discards stale response on config change, and uses role=alert on error', async () => {
    let resolveTest!: (value: {
      ok: boolean;
      provider_type: 'open_list';
      version: string;
      root_path: string;
      sample_entries: number;
      message: string;
    }) => void;
    const testSpy = vi.spyOn(drivesApi, 'testSource').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveTest = resolve;
        })
    );

    const onChange = vi.fn();
    render(
      <OpenListConfigFields
        config={{ ...createDefaultOpenListConfig(), host: 'http://127.0.0.1:5244' }}
        onChange={onChange}
      />
    );

    const testBtn = screen.getByRole('button', { name: /测试 OpenList 连接/ });
    fireEvent.click(testBtn);
    fireEvent.click(testBtn);

    expect(testSpy).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: /正在测试/ })).toHaveAttribute('aria-busy', 'true');

    // Editing host invalidates in-flight test result
    fireEvent.change(screen.getByLabelText(/OpenList 服务地址/, { selector: 'input' }), {
      target: { value: 'https://alist.new.lan' },
    });
    resolveTest({
      ok: true,
      provider_type: 'open_list',
      version: 'v3.41.0',
      root_path: '/',
      sample_entries: 5,
      message: '旧结果应被忽略',
    });
    await Promise.resolve();
    expect(screen.queryByText(/旧结果应被忽略/)).not.toBeInTheDocument();

    // Error response renders with role=alert
    testSpy.mockRejectedValueOnce(new Error('连接被拒绝'));
    fireEvent.click(screen.getByRole('button', { name: /测试 OpenList 连接/ }));
    expect(await screen.findByRole('alert')).toHaveTextContent('连接被拒绝');
    testSpy.mockRestore();
  });

  it('blocks malformed OpenList URLs before calling testSource and clamps out-of-range QPS values on blur', () => {
    const onChange = vi.fn();
    const testSpy = vi.spyOn(drivesApi, 'testSource');

    function StatefulOpenListFields() {
      const [cfg, setCfg] = useState(() => ({
        ...createDefaultOpenListConfig(),
        host: 'http://',
      }));
      return (
        <OpenListConfigFields
          config={cfg}
          onChange={(next) => {
            onChange(next);
            setCfg(next);
          }}
        />
      );
    }

    render(<StatefulOpenListFields />);

    fireEvent.click(screen.getByRole('button', { name: /测试 OpenList 连接/ }));
    expect(testSpy).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent('请输入有效的 OpenList 服务地址');

    const qpsInput = screen.getByLabelText(/请求限速/, { selector: 'input' });

    // Typing "0" then "0.5" or "0.2" must not clamp mid-keystroke
    fireEvent.change(qpsInput, { target: { value: '0' } });
    expect(qpsInput).toHaveValue(0);
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ qps_limit: 0 }));

    fireEvent.change(qpsInput, { target: { value: '0.5' } });
    expect(qpsInput).toHaveValue(0.5);
    fireEvent.blur(qpsInput);
    expect(qpsInput).toHaveValue(0.5);
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ qps_limit: 0.5 }));

    fireEvent.change(qpsInput, { target: { value: '0' } });
    fireEvent.change(qpsInput, { target: { value: '0.2' } });
    fireEvent.blur(qpsInput);
    expect(qpsInput).toHaveValue(0.2);
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ qps_limit: 0.2 }));

    // Out-of-range values clamp on blur
    fireEvent.change(qpsInput, { target: { value: '0' } });
    fireEvent.blur(qpsInput);
    expect(qpsInput).toHaveValue(0.1);
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ qps_limit: 0.1 }));

    fireEvent.change(qpsInput, { target: { value: '99' } });
    fireEvent.blur(qpsInput);
    expect(qpsInput).toHaveValue(20);
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ qps_limit: 20 }));
    testSpy.mockRestore();
  });
});
