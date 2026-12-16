import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { makeTask } from '../../../test/fixtures';
import { TooltipProvider } from '../../UiPrimitives';
import { TaskMappingsCell } from './TaskMappingsCell';

describe('TaskMappingsCell', () => {
  it('renders FormattedPath and PathDisplay disclosures for mappings and output dir with zero axe violations', async () => {
    const user = userEvent.setup();
    const longCloudPath = '/番剧/2025春季新番/[Sakurato] 葬送的芙莉莲 Sousou no Frieren';
    const longOutputDir = '/mnt/media/strm/anime/2025-spring/frieren-bdrip-1080p';
    const task = makeTask({ strm_output_dir: longOutputDir });
    const mappings = [
      {
        cloud_path: longCloudPath,
        cloud_folder_id: 'f1',
        strm_sub_dir: 'Anime/Frieren-S01',
        local_mount_path: '',
      },
      {
        cloud_path: '/Movies/4K',
        cloud_folder_id: 'f2',
        strm_sub_dir: '',
        local_mount_path: '',
      },
      {
        cloud_path: '/Docs/Extra',
        cloud_folder_id: 'f3',
        strm_sub_dir: '',
        local_mount_path: '',
      },
    ];

    const { container } = render(
      <TooltipProvider delayDuration={0}>
        <table>
          <tbody>
            <tr>
              <TaskMappingsCell task={task} mappings={mappings} />
            </tr>
          </tbody>
        </table>
      </TooltipProvider>
    );

    expect(screen.getByText('+1')).toBeInTheDocument();
    expect(container.querySelector('[title]')).toBeNull();

    const cloudTrigger = screen.getByRole('button', { name: longCloudPath });
    const leafEl = cloudTrigger.querySelector('.text-ink-primary');
    expect(leafEl).toHaveTextContent('[Sakurato] 葬送的芙莉莲 Sousou no Frieren');
    expect(leafEl?.className).toContain('max-w-[65%]');
    expect(leafEl?.className).toContain('overflow-hidden');
    expect(cloudTrigger.querySelector('[data-path-tail]')).not.toBeNull();
    await user.click(cloudTrigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(longCloudPath);
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });

    const outTrigger = screen.getByRole('button', { name: longOutputDir });
    await user.click(outTrigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(longOutputDir);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
