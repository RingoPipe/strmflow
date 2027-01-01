import { describe, expect, it } from 'vitest';
import { makeTask } from '../../test/fixtures';
import type { CloudStatusRule, StrmMode } from '../../types/config';
import {
  TASK_FIELD_TAB_MAP,
  getInitialTaskFieldErrors,
  getMissingMountCheckError,
  getValidationToastMessage,
  reconcileTaskFieldErrors,
  validateTaskFields,
} from './taskValidation';

function makeMountCheckRule(overrides: Partial<CloudStatusRule> = {}): CloudStatusRule {
  return {
    id: 'mc-1',
    name: 'Default Check',
    enabled: true,
    sign_file: '/mnt/rclone/.alive',
    sign_file_url: '',
    ...overrides,
  };
}

describe('taskValidation', () => {
  describe('getMissingMountCheckError', () => {
    it('returns undefined for empty, whitespace, or undefined group IDs', () => {
      expect(getMissingMountCheckError(undefined, [])).toBeUndefined();
      expect(getMissingMountCheckError('', [])).toBeUndefined();
      expect(getMissingMountCheckError('   ', [])).toBeUndefined();
    });

    it('matches existing rules after trimming surrounding whitespace', () => {
      const rules = [makeMountCheckRule({ id: ' mc-1 ' })];
      expect(getMissingMountCheckError('mc-1', rules)).toBeUndefined();
      expect(getMissingMountCheckError('  mc-1  ', rules)).toBeUndefined();
    });

    it('returns a descriptive error when the referenced rule does not exist', () => {
      const rules = [makeMountCheckRule({ id: 'mc-1' })];
      expect(getMissingMountCheckError('mc-missing', rules)).toContain('mc-missing');
    });
  });

  describe('getInitialTaskFieldErrors', () => {
    it('returns empty object when mount check rule is valid or unset', () => {
      const rules = [makeMountCheckRule({ id: 'mc-1' })];
      expect(getInitialTaskFieldErrors(makeTask({ mount_check_group_id: '' }), rules)).toEqual({});
      expect(getInitialTaskFieldErrors(makeTask({ mount_check_group_id: 'mc-1' }), rules)).toEqual(
        {}
      );
    });

    it('flags missing mount_check_group_id on open', () => {
      const errors = getInitialTaskFieldErrors(
        makeTask({ mount_check_group_id: 'mc-deleted' }),
        []
      );
      expect(errors.mount_check_group_id).toContain('mc-deleted');
    });
  });

  describe('validateTaskFields', () => {
    it('returns empty errors for a valid local task even without cloud_base_url', () => {
      const task = makeTask({
        name: 'Valid Local Task',
        strm_output_dir: '/strm/local',
        local_mount_root: '/mnt/gd',
        strm_mode: 'local',
        cloud_base_url: '',
        mount_check_group_id: 'mc-1',
      });
      expect(validateTaskFields(task, [makeMountCheckRule({ id: 'mc-1' })])).toEqual({});
    });

    it('rejects empty mount roots in local mode and overlapping output/mount paths', () => {
      const missingMount = makeTask({
        strm_mode: 'local',
        strm_output_dir: '/E/Drama',
        local_mount_root: '',
        folder_mappings: [
          {
            cloud_path: '/ansgwrt/EMBY/Drama',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
      });
      const missingErrors = validateTaskFields(missingMount, []);
      expect(missingErrors.local_mount_root).toContain('本地挂载根目录');
      expect(TASK_FIELD_TAB_MAP.local_mount_root).toBe('dirs');

      const overlapSame = makeTask({
        strm_mode: 'local',
        strm_output_dir: '/Y/Drama',
        local_mount_root: '/Y/Drama',
      });
      expect(validateTaskFields(overlapSame, []).strm_output_dir).toContain('重合或互相包含');

      const overlapParent = makeTask({
        strm_mode: 'local',
        strm_output_dir: '/Y/Drama',
        local_mount_root: '/Y',
      });
      expect(validateTaskFields(overlapParent, []).strm_output_dir).toContain('重合或互相包含');

      const siblingOk = makeTask({
        strm_mode: 'local',
        strm_output_dir: '/E/Drama',
        local_mount_root: '/E/Drama2',
      });
      expect(validateTaskFields(siblingOk, [])).toEqual({});
    });

    it('validates all required fields including whitespace-only values and cloud mode URL', () => {
      const task = makeTask({
        name: '   ',
        strm_output_dir: '  ',
        mount_check_group_id: 'mc-gone',
        folder_mappings: [
          {
            cloud_path: '   ',
            cloud_folder_id: '',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
        cloud_monitor_path: '',
        strm_mode: 'cloud',
        cloud_base_url: '   ',
      });

      const errors = validateTaskFields(task, []);
      expect(errors).toEqual({
        name: '请填写任务名称',
        strm_output_dir: '请填写 STRM 输出根目录',
        mount_check_group_id: expect.stringContaining('mc-gone'),
        folder_mappings: '请至少填写一条监控目录路径',
        cloud_base_url: '远程直链模式下请填写服务地址 (Base URL)',
      });
    });

    it('flags missing strm_mode when unset at runtime', () => {
      const task = makeTask({
        strm_mode: '' as StrmMode,
      });
      const errors = validateTaskFields(task, []);
      expect(errors.strm_mode).toBe('请选择内容生成模式');
      expect(TASK_FIELD_TAB_MAP.strm_mode).toBe('strm');
    });

    it('allows non-HTTP custom cloud_base_url prefixes and valid 0 / sub-0.01 circuit breaker thresholds', () => {
      const smbTask = makeTask({
        strm_mode: 'cloud',
        cloud_link_type: 'custom',
        cloud_base_url: 'smb://nas.local/media',
        circuit_breaker_enabled: true,
        max_delete_count: 0,
        max_delete_ratio: 0,
      });
      expect(validateTaskFields(smbTask, [])).toEqual({});

      const mountPathTask = makeTask({
        strm_mode: 'cloud',
        cloud_link_type: 'custom',
        cloud_base_url: '/mnt/media',
        circuit_breaker_enabled: true,
        max_delete_count: 1_000_000,
        max_delete_ratio: 0.005,
      });
      expect(validateTaskFields(mountPathTask, [])).toEqual({});
    });

    it('rejects control characters in cloud_base_url, NUL bytes in paths, and out-of-range numeric bounds', () => {
      const task = makeTask({
        name: 'Boundary Task',
        strm_output_dir: '/strm/\0bad',
        folder_mappings: [
          {
            cloud_path: '/Movies\0evil',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
        poll_interval_seconds: -5,
        full_sync_interval_hours: 1.5,
        strm_mode: 'cloud',
        cloud_base_url: 'https://a.com/\r\n',
        min_video_size_mb: Number.NaN,
        circuit_breaker_enabled: true,
        max_delete_count: -1,
        max_delete_ratio: 1.5,
      });

      const errors = validateTaskFields(task, []);
      expect(errors).toEqual({
        strm_output_dir: 'STRM 输出根目录不能包含非法空字符',
        folder_mappings: '目录映射路径不能包含非法空字符',
        poll_interval_seconds: '增量轮询间隔须为大于等于 0 的整数',
        full_sync_interval_hours: '定期全量对账间隔须为大于等于 0 的整数',
        cloud_base_url: '服务地址 (Base URL) 不能包含非法控制字符',
        min_video_size_mb: '最小文件体积不能小于 0',
        max_delete_count: '单次删除数量上限须为 0 ~ 1000000 之间的整数',
        max_delete_ratio: '单次删除比例上限须在 0.0 ~ 1.0 之间',
      });
      expect(TASK_FIELD_TAB_MAP.poll_interval_seconds).toBe('schedule');
      expect(TASK_FIELD_TAB_MAP.min_video_size_mb).toBe('filter');
      expect(TASK_FIELD_TAB_MAP.max_delete_count).toBe('clean');

      const overMaxCount = makeTask({
        strm_mode: 'cloud',
        cloud_base_url: 'https://a.com/\0bad',
        circuit_breaker_enabled: true,
        max_delete_count: 1_000_001,
        max_delete_ratio: -0.01,
      });
      const overMaxErrors = validateTaskFields(overMaxCount, []);
      expect(overMaxErrors.cloud_base_url).toBe('服务地址 (Base URL) 不能包含非法控制字符');
      expect(overMaxErrors.max_delete_count).toBe('单次删除数量上限须为 0 ~ 1000000 之间的整数');
      expect(overMaxErrors.max_delete_ratio).toBe('单次删除比例上限须在 0.0 ~ 1.0 之间');
    });

    it('skips circuit breaker threshold validation when circuit_breaker_enabled is false and tolerates partial payloads', () => {
      const task = makeTask({
        circuit_breaker_enabled: false,
        max_delete_count: -1,
        max_delete_ratio: 2,
      });
      expect(validateTaskFields(task, [])).toEqual({});

      const partialTask = {
        ...makeTask(),
        name: undefined as unknown as string,
        strm_output_dir: undefined as unknown as string,
        cloud_base_url: undefined as unknown as string,
        strm_mode: 'cloud' as const,
      };
      const errors = validateTaskFields(partialTask, undefined as unknown as CloudStatusRule[]);
      expect(errors.name).toBe('请填写任务名称');
      expect(errors.strm_output_dir).toBe('请填写 STRM 输出根目录');
      expect(errors.cloud_base_url).toBe('远程直链模式下请填写服务地址 (Base URL)');
    });
  });

  describe('reconcileTaskFieldErrors', () => {
    it('returns the exact same reference when no relevant field changed', () => {
      const prev = makeTask({ name: '', strm_output_dir: '' });
      const next = { ...prev, poll_interval_seconds: 600 };
      const curr = { name: '请填写任务名称' };
      expect(reconcileTaskFieldErrors(curr, prev, next, [])).toBe(curr);
    });

    it('clears name, strm_output_dir, folder_mappings, strm_mode, and cloud_base_url errors on edit', () => {
      const prev = makeTask({
        name: '',
        strm_output_dir: '',
        folder_mappings: [],
        cloud_monitor_path: '',
        strm_mode: '' as StrmMode,
        cloud_base_url: '',
      });
      const next = makeTask({
        name: 'Fixed',
        strm_output_dir: '/strm',
        folder_mappings: [
          {
            cloud_path: '/Movies',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
        strm_mode: 'cloud',
        cloud_base_url: 'https://alist.example.com',
      });
      const curr = {
        name: '请填写任务名称',
        strm_output_dir: '请填写 STRM 输出根目录',
        folder_mappings: '请至少填写一条监控目录路径',
        strm_mode: '请选择内容生成模式',
        cloud_base_url: '远程直链模式下请填写服务地址 (Base URL)',
      };

      expect(reconcileTaskFieldErrors(curr, prev, next, [])).toEqual({});
    });

    it('clears folder_mappings error when legacy cloud_monitor_path changes', () => {
      const sharedMappings = makeTask().folder_mappings;
      const prev = makeTask({ folder_mappings: sharedMappings, cloud_monitor_path: '' });
      const next = { ...prev, cloud_monitor_path: '/Anime' };
      const curr = { folder_mappings: '请至少填写一条监控目录路径' };

      expect(reconcileTaskFieldErrors(curr, prev, next, [])).toEqual({});
    });

    it('clears cloud_base_url error when switching strm_mode away from cloud', () => {
      const prev = makeTask({ strm_mode: 'cloud', cloud_base_url: '' });
      const next = { ...prev, strm_mode: 'local' as const };
      const curr = { cloud_base_url: '远程直链模式下请填写服务地址 (Base URL)' };

      expect(reconcileTaskFieldErrors(curr, prev, next, [])).toEqual({});
    });

    it('sets, updates, and clears mount_check_group_id errors dynamically', () => {
      const rules = [makeMountCheckRule({ id: 'mc-valid' })];
      const base = makeTask({ mount_check_group_id: '' });

      const withInvalid = reconcileTaskFieldErrors(
        {},
        base,
        { ...base, mount_check_group_id: 'mc-bad-1' },
        rules
      );
      expect(withInvalid.mount_check_group_id).toContain('mc-bad-1');

      const withOtherInvalid = reconcileTaskFieldErrors(
        withInvalid,
        { ...base, mount_check_group_id: 'mc-bad-1' },
        { ...base, mount_check_group_id: 'mc-bad-2' },
        rules
      );
      expect(withOtherInvalid.mount_check_group_id).toContain('mc-bad-2');

      const cleared = reconcileTaskFieldErrors(
        withOtherInvalid,
        { ...base, mount_check_group_id: 'mc-bad-2' },
        { ...base, mount_check_group_id: 'mc-valid' },
        rules
      );
      expect(cleared).toEqual({});

      // Switching between two valid values leaves error map unchanged by reference.
      const unchanged = reconcileTaskFieldErrors(
        cleared,
        { ...base, mount_check_group_id: 'mc-valid' },
        { ...base, mount_check_group_id: '' },
        rules
      );
      expect(unchanged).toBe(cleared);
    });
  });

  describe('getValidationToastMessage', () => {
    it('prioritizes combined name and output dir prompt when either field is invalid', () => {
      expect(getValidationToastMessage({ name: '请填写任务名称' }, 'name')).toBe(
        '请填写任务名称与输出根目录'
      );
      expect(
        getValidationToastMessage({ strm_output_dir: '请填写 STRM 输出根目录' }, 'strm_output_dir')
      ).toBe('请填写任务名称与输出根目录');
    });

    it('returns the specific error for other fields and falls back when missing', () => {
      expect(
        getValidationToastMessage(
          { cloud_base_url: '远程直链模式下请填写服务地址 (Base URL)' },
          'cloud_base_url'
        )
      ).toBe('远程直链模式下请填写服务地址 (Base URL)');
      expect(getValidationToastMessage({}, 'folder_mappings')).toBe('请检查必填项');
    });
  });
});
