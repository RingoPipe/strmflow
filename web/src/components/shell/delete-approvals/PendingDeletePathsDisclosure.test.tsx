import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { PendingDeletePathsDisclosure } from './PendingDeletePathsDisclosure';

describe('PendingDeletePathsDisclosure', () => {
  it('toggles visibility, filters paths, renders empty search state, and paginates results', async () => {
    const user = userEvent.setup();
    const paths = Array.from({ length: 120 }, (_, i) => `[STRM] /data/strm/Item_${i}.strm`);

    const { container } = render(
      <PendingDeletePathsDisclosure summaryLabel="本次待删路径 (120)" allPaths={paths} />
    );

    const toggle = screen.getByRole('button', { name: '本次待删路径 (120)' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('已显示 100 / 120')).toBeInTheDocument();
    expect(screen.getByText('剩余 20 项未展开')).toBeInTheDocument();

    const search = screen.getByRole('searchbox', { name: '筛选待删路径' });
    await user.type(search, 'non-existent-keyword');
    expect(screen.getByText('未找到匹配的待删路径')).toBeInTheDocument();
    expect(screen.getByText('已显示 0 / 0（总计 120）')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '显示全部' })).not.toBeInTheDocument();

    await user.clear(search);
    await user.click(screen.getByRole('button', { name: '显示全部' }));
    expect(screen.getByText('已显示 120 / 120')).toBeInTheDocument();
    expect(screen.getByText('[STRM] /data/strm/Item_119.strm')).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('searchbox', { name: '筛选待删路径' })).not.toBeInTheDocument();
  });
});
