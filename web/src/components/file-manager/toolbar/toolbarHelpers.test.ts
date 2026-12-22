import { describe, expect, it } from 'vitest';
import type { FmListResp } from '../../../types/filemanager';
import { makeMedium } from '../../../test/fixtures';
import {
  KIND_FILTER_OPTIONS,
  buildBreadcrumbTargetKey,
  formatGlobalSearchSummary,
  formatMediumOptionLabel,
  getSearchFieldConfig,
  resolveGdriveAccountSummary,
} from './toolbarHelpers';

describe('toolbarHelpers', () => {
  it('exposes the expected file kind filter options', () => {
    expect(KIND_FILTER_OPTIONS.map((o) => o.value)).toEqual([
      'all',
      'dir',
      'video',
      'strm',
      'subtitle',
      'image',
      'text',
    ]);
  });

  it('formats medium option labels with optional read-only suffix', () => {
    const local = makeMedium({ label: 'STRM', subtitle: '/data/strm', read_only: true });
    expect(formatMediumOptionLabel(local)).toBe('STRM (/data/strm)');
    expect(formatMediumOptionLabel(local, true)).toBe('STRM (/data/strm) [只读]');

    const writable = makeMedium({ label: 'Drive', subtitle: 'Shared', read_only: false });
    expect(formatMediumOptionLabel(writable, true)).toBe('Drive (Shared)');
  });

  it('builds stable breadcrumb drop-target keys', () => {
    expect(buildBreadcrumbTargetKey({ id: 'folder-1', path: '/Movies/2025' })).toBe(
      'bc:folder-1:/Movies/2025'
    );
  });

  it('returns search field label and placeholder for local and global modes', () => {
    expect(getSearchFieldConfig('local', false)).toEqual({
      label: '过滤当前目录',
      placeholder: '过滤当前目录...',
    });
    expect(getSearchFieldConfig('global', false)).toEqual({
      label: '全局搜索文件',
      placeholder: '按回车递归搜索当前目录...',
    });
    expect(getSearchFieldConfig('global', true)).toEqual({
      label: '全局搜索文件',
      placeholder: '按回车秒搜全盘目录树...',
    });
  });

  it('resolves GDrive account summary with listing precedence and sensible fallbacks', () => {
    const medium = makeMedium({
      medium: 'gdrive',
      group: 'gdrive',
      account_email: 'medium@example.com',
      account_name: 'Medium Account',
      read_stream_summary: '读流：号池 A',
      write_stream_summary: '写流：主账号',
    });

    const listing: FmListResp = {
      medium: 'gdrive',
      drive_id: 'drv-1',
      current_path: '/',
      current_id: 'drv-1',
      source: 'tree',
      read_only: false,
      account_email: 'listing@example.com',
      account_name: 'Listing Account',
      read_stream_summary: '读流：号池 B',
      write_stream_summary: '写流：SA-1',
      breadcrumbs: [],
      entries: [],
    };

    expect(resolveGdriveAccountSummary(medium, listing, false)).toEqual({
      accountEmail: 'listing@example.com',
      accountName: 'Listing Account',
      readStreamSummary: '读流：号池 B',
      writeStreamSummary: '写流：SA-1',
    });

    const bareMedium = makeMedium({
      medium: 'gdrive',
      group: 'gdrive',
      account_email: '',
      account_name: '',
      read_stream_summary: '',
      write_stream_summary: '',
    });

    expect(resolveGdriveAccountSummary(bareMedium, null, true)).toEqual({
      accountEmail: '',
      accountName: '未绑定',
      readStreamSummary: '读流：单账号',
      writeStreamSummary: '只读锁定',
    });

    expect(resolveGdriveAccountSummary(bareMedium, null, false).writeStreamSummary).toBe('可写');
  });

  it('formats global search summary with and without truncation suffix', () => {
    expect(formatGlobalSearchSummary('Inception', 3, false)).toBe('全局搜索「Inception」找到 3 项');
    expect(formatGlobalSearchSummary('mkv', 200, true)).toBe(
      '全局搜索「mkv」找到 200 项（仅展示前 200 项）'
    );
  });
});
