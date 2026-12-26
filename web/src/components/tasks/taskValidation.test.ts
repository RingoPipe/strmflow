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
        strm_mode: 'local',
        cloud_base_url: '',
        mount_check_group_id: 'mc-1',
      });
      expect(validateTaskFields(task, [makeMountCheckRule({ id: 'mc-1' })])).toEqual({});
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
