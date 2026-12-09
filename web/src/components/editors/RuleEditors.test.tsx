import { useState } from 'react';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { api } from '../../api';
import type { PathRule, RegexMappingRule } from '../../types';
import { HeadersEditor, PathRulesEditor, RegexRulesEditor } from './RuleEditors';

describe('RuleEditors', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  describe('PathRulesEditor', () => {
    it('adds, edits, and removes path prefix mapping rules', async () => {
      const user = userEvent.setup();
      let latest: PathRule[] = [{ from_prefix: '/gd1', to_prefix: '/mnt/gd1' }];

      function Harness() {
        const [rules, setRules] = useState<PathRule[]>(latest);
        return (
          <PathRulesEditor
            rules={rules}
            fromPlaceholder="云端前缀"
            toPlaceholder="本地前缀"
            onChange={(next) => {
              latest = next;
              setRules(next);
            }}
          />
        );
      }

      const { container } = render(<Harness />);

      const from1 = screen.getByLabelText('云端前缀 1');
      const to1 = screen.getByLabelText('本地前缀 1');
      expect(from1).toHaveValue('/gd1');
      expect(to1).toHaveValue('/mnt/gd1');

      await user.clear(from1);
      await user.type(from1, '/gd2');
      await user.clear(to1);
      await user.type(to1, '/mnt/gd2');
      expect(latest).toEqual([{ from_prefix: '/gd2', to_prefix: '/mnt/gd2' }]);

      // Add a second rule
      await user.click(screen.getByRole('button', { name: '添加前缀映射' }));
      expect(latest).toHaveLength(2);
      expect(screen.getByLabelText('云端前缀 2')).toHaveValue('');

      // Remove first rule
      await user.click(screen.getByRole('button', { name: '删除第 1 条前缀映射' }));
      expect(latest).toEqual([{ from_prefix: '', to_prefix: '' }]);

      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);
    });
  });

  describe('RegexRulesEditor', () => {
    it('adds, edits, removes regex rules and runs regex preview with matched, unmatched, and error feedback', async () => {
      const user = userEvent.setup();
      const sharedRules: RegexMappingRule[] = [{ regex: '^/shared/(.*)$', replacement: '/s/$1' }];
      const previewSpy = vi
        .spyOn(api, 'previewRegexRules')
        .mockResolvedValueOnce({ output_path: '/gd2/动漫/S01E01.mkv', matched: true })
        .mockResolvedValueOnce({ output_path: '/other/file.mkv', matched: false })
        .mockRejectedValueOnce(new Error('无效正则表达式: unclosed group'));

      let latest: RegexMappingRule[] = [{ regex: '^/my-drive/(.*)$', replacement: '/gd2/$1' }];

      function Harness() {
        const [rules, setRules] = useState<RegexMappingRule[]>(latest);
        return (
          <RegexRulesEditor
            rules={rules}
            sharedRules={sharedRules}
            onChange={(next) => {
              latest = next;
              setRules(next);
            }}
          />
        );
      }

      const { container } = render(<Harness />);

      // Edit existing rule
      const regexInput = screen.getByLabelText('正则表达式 1');
      const replInput = screen.getByLabelText('替换值 1');
      await user.clear(replInput);
      await user.type(replInput, '/media/$1');
      expect(latest[0]).toEqual({ regex: '^/my-drive/(.*)$', replacement: '/media/$1' });
      expect(regexInput).toHaveValue('^/my-drive/(.*)$');

      // Add and remove second rule
      await user.click(screen.getByRole('button', { name: '添加正则规则' }));
      expect(latest).toHaveLength(2);
      await user.click(screen.getByRole('button', { name: '删除第 2 条正则规则' }));
      expect(latest).toHaveLength(1);

      // Run matched preview
      await user.click(screen.getByRole('button', { name: '测试匹配' }));
      expect(previewSpy).toHaveBeenCalledWith({
        sample_path: '/my-drive/动漫/S01E01.mkv',
        shared_rules: sharedRules,
        rules: latest,
      });
      expect(await screen.findByText('[命中]')).toBeInTheDocument();
      expect(screen.getByText('/gd2/动漫/S01E01.mkv')).toBeInTheDocument();

      // Update sample path and run unmatched preview
      const sampleInput = screen.getByLabelText('测试路径');
      await user.clear(sampleInput);
      await user.type(sampleInput, '/other/file.mkv');
      await user.click(screen.getByRole('button', { name: '测试匹配' }));
      expect(await screen.findByText('[未命中]')).toBeInTheDocument();
      expect(screen.getByText('/other/file.mkv')).toBeInTheDocument();

      // Validation / API error feedback
      await user.click(screen.getByRole('button', { name: '测试匹配' }));
      await waitFor(() => {
        expect(screen.getByText('无效正则表达式: unclosed group')).toBeInTheDocument();
      });

      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);
    });

    it('hides the regex tester when showTester is false', () => {
      render(<RegexRulesEditor rules={[]} onChange={vi.fn()} showTester={false} />);
      expect(screen.queryByLabelText('测试路径')).not.toBeInTheDocument();
      expect(screen.queryByRole('button', { name: '测试匹配' })).not.toBeInTheDocument();
    });
  });

  describe('HeadersEditor', () => {
    it('adds uniquely named headers, renames keys preserving order, updates values, and removes headers', async () => {
      const user = userEvent.setup();
      let latest: Record<string, string> = {
        Authorization: 'Bearer abc',
        'X-Header-2': 'existing',
      };

      function Harness() {
        const [headers, setHeaders] = useState<Record<string, string>>(latest);
        return (
          <HeadersEditor
            headers={headers}
            onChange={(next) => {
              latest = next;
              setHeaders(next);
            }}
          />
        );
      }

      const { container } = render(<Harness />);

      // Add header skips existing X-Header-2 collision and creates X-Header-3
      await user.click(screen.getByRole('button', { name: '添加请求头' }));
      expect(Object.keys(latest)).toEqual(['Authorization', 'X-Header-2', 'X-Header-3']);

      // Edit value of first header
      const val1 = screen.getByLabelText('Header 值 1');
      await user.clear(val1);
      await user.type(val1, 'Bearer xyz');
      expect(latest.Authorization).toBe('Bearer xyz');

      // Rename first header key while preserving key order
      const key1 = screen.getByLabelText('Header 名称 1');
      await user.clear(key1);
      await user.type(key1, 'X-Token');
      expect(Object.keys(latest)).toEqual(['X-Token', 'X-Header-2', 'X-Header-3']);
      expect(latest['X-Token']).toBe('Bearer xyz');

      // Remove second header
      await user.click(screen.getByRole('button', { name: '删除第 2 条请求头' }));
      expect(latest).toEqual({ 'X-Token': 'Bearer xyz', 'X-Header-3': '' });

      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);
    });
  });
});
