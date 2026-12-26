import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TelegramRichPreview } from './TelegramRichPreview';

describe('TelegramRichPreview', () => {
  afterEach(() => {
    document.documentElement.classList.remove('dark');
  });

  it('renders empty-content fallback, hides toolbar when requested, and shows HTML badge', () => {
    render(
      <TelegramRichPreview
        htmlText=""
        parseMode="standard"
        isEmbyEvent={false}
        showEmbyButtons={false}
        showToolbar={false}
        compact
      />
    );

    expect(screen.getByText('模板内容为空')).toBeInTheDocument();
    expect(screen.getByText('HTML')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '手机' })).not.toBeInTheDocument();
  });

  it('switches device width, toggles theme manually, and resets theme to auto on html.dark mutation', async () => {
    const user = userEvent.setup();

    const { container } = render(
      <TelegramRichPreview
        htmlText="<b>Hello</b> Telegram"
        parseMode="rich"
        isEmbyEvent={false}
        showEmbyButtons={false}
      />
    );

    expect(screen.getByText('Rich')).toBeInTheDocument();
    expect(container.querySelector('.max-w-\\[392px\\]')).not.toBeNull();

    await user.click(screen.getByRole('button', { name: '手机' }));
    expect(container.querySelector('.max-w-\\[300px\\]')).not.toBeNull();

    // Manually switch to dark bubble theme
    const themeToggle = screen.getByRole('button', { name: '切换暗色气泡' });
    await user.click(themeToggle);
    expect(screen.getByRole('button', { name: '切换浅色气泡' })).toBeInTheDocument();

    // Mutate documentElement.classList to trigger MutationObserver sync back to 'auto'
    await act(async () => {
      document.documentElement.classList.add('dark');
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '切换浅色气泡' })).toBeInTheDocument();
    });

    await act(async () => {
      document.documentElement.classList.remove('dark');
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '切换暗色气泡' })).toBeInTheDocument();
    });
  });

  it('renders Emby poster style with blurred backdrop, handles image error fallback, and renders inline buttons', async () => {
    const user = userEvent.setup();
    const onPosterStyleChange = vi.fn();

    const { container } = render(
      <TelegramRichPreview
        htmlText="<b>葬送的芙莉莲</b>"
        parseMode="rich"
        isEmbyEvent
        showEmbyButtons
        posterStyle="poster"
        onPosterStyleChange={onPosterStyleChange}
        scenarioKey="emby_episode"
        inlineButtons={[
          [
            { text: '打开 Emby', url: 'https://emby.example.com', style: 'primary' },
            { text: 'TMDB', url: 'https://tmdb.org/tv/1', style: 'success' },
          ],
        ]}
      />
    );

    const posterImg = screen.getByAltText('Emby 媒体封面预览');
    expect(posterImg).toBeInTheDocument();
    expect(container.querySelectorAll('img')).toHaveLength(2);

    // Switch poster style via toolbar
    await user.click(screen.getByRole('button', { name: '横版' }));
    expect(onPosterStyleChange).toHaveBeenCalledWith('backdrop');

    // Trigger image load error to exercise failedPosterUrl fallback
    fireEvent.error(posterImg);
    expect(screen.queryByAltText('Emby 媒体封面预览')).not.toBeInTheDocument();

    expect(screen.getByText('打开 Emby')).toBeInTheDocument();
    expect(screen.getByText('TMDB')).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
