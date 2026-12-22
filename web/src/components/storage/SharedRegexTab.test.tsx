import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { RegexMappingRule } from '../../types/common';
import { installFetchRouter, jsonResponse } from '../../test/fixtures';
import { SharedRegexTab } from './SharedRegexTab';

describe('SharedRegexTab', () => {
  it('renders panel with regex editor and live tester showing match and error feedback', async () => {
    const user = userEvent.setup();
    let failPreview = false;
    installFetchRouter({
      'POST /api/test/regex-preview': () =>
        failPreview
          ? jsonResponse({ error: '正则语法错误' }, 400)
          : { output_path: '/gd2/动漫/S01E01.mkv', matched: true },
    });

    const onChangeSpy = vi.fn();

    function Harness() {
      const [rules, setRules] = useState<RegexMappingRule[]>([]);
      return (
        <SharedRegexTab
          rules={rules}
          onChange={(next) => {
            setRules(next);
            onChangeSpy(next);
          }}
        />
      );
    }

    const { container } = render(<Harness />);

    expect(screen.getByText('全局 Rclone 正则路径映射')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /添加正则规则/ }));
    await user.type(screen.getByLabelText('正则表达式 1'), '^/my-drive/(.*)$');
    await user.type(screen.getByLabelText('替换值 1'), '/gd2/$1');
    expect(onChangeSpy).toHaveBeenLastCalledWith([
      { regex: '^/my-drive/(.*)$', replacement: '/gd2/$1' },
    ]);

    await user.click(screen.getByRole('button', { name: /测试匹配/ }));
    expect(await screen.findByText('[命中]')).toBeInTheDocument();
    expect(screen.getByText('/gd2/动漫/S01E01.mkv')).toBeInTheDocument();

    failPreview = true;
    await user.click(screen.getByRole('button', { name: /测试匹配/ }));
    expect(await screen.findByText('正则语法错误')).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
