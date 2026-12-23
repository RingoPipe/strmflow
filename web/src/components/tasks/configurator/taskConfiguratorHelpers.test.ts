import { describe, expect, it } from 'vitest';
import { makeTask } from '../../../test/fixtures';
import {
  buildTaskConfiguratorTabs,
  getTaskConfiguratorTabErrors,
  getTaskConfiguratorTitle,
} from './taskConfiguratorHelpers';

describe('taskConfiguratorHelpers', () => {
  it('formats create vs edit modal titles', () => {
    expect(getTaskConfiguratorTitle(makeTask({ id: '', name: '任意名称' }))).toBe('新建同步任务');
    expect(getTaskConfiguratorTitle(makeTask({ id: 'task-1', name: '影剧同步' }))).toBe(
      '编辑任务 - 影剧同步'
    );
  });

  it('derives dirs and strm tab error indicators from fieldErrors', () => {
    expect(getTaskConfiguratorTabErrors({})).toEqual({
      hasDirsError: false,
      hasStrmError: false,
    });
    expect(getTaskConfiguratorTabErrors({ name: '必填' })).toEqual({
      hasDirsError: true,
      hasStrmError: false,
    });
    expect(getTaskConfiguratorTabErrors({ mount_check_group_id: '无效' })).toEqual({
      hasDirsError: true,
      hasStrmError: false,
    });
    expect(getTaskConfiguratorTabErrors({ cloud_base_url: 'URL 无效' })).toEqual({
      hasDirsError: false,
      hasStrmError: true,
    });
    expect(
      getTaskConfiguratorTabErrors({ folder_mappings: '至少一项', strm_mode: '不支持' })
    ).toEqual({
      hasDirsError: true,
      hasStrmError: true,
    });
  });

  it('builds the six configuration tabs with effective mapping count and error flags', () => {
    const task = makeTask({
      folder_mappings: [
        { cloud_path: '/Movies', cloud_folder_id: 'f1', strm_sub_dir: '', local_mount_path: '' },
        { cloud_path: '/Series', cloud_folder_id: 'f2', strm_sub_dir: '', local_mount_path: '' },
      ],
    });
    const tabs = buildTaskConfiguratorTabs(task, {
      strm_output_dir: '不能为空',
      strm_mode: '无效',
    });

    expect(tabs.map((t) => t.key)).toEqual(['dirs', 'schedule', 'strm', 'filter', 'meta', 'clean']);
    expect(tabs[0]).toMatchObject({ key: 'dirs', count: 2, hasError: true });
    expect(tabs[2]).toMatchObject({ key: 'strm', hasError: true });
  });
});
