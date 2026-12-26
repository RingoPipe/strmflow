import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { DESKTOP_REDIRECT_URI } from '../addAccountHelpers';
import { OAuthRedirectUriField } from './OAuthRedirectUriField';

describe('OAuthRedirectUriField', () => {
  it('supports manual edits and global default, current origin, and desktop presets', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    render(
      <OAuthRedirectUriField
        redirectUri="https://example.com/initial"
        defaultOAuthRedirectUri="  https://global.example.com/api/oauth/callback  "
        onChange={onChange}
      />
    );

    const input = screen.getByLabelText(/Redirect URI/, {
      selector: 'input',
    }) as HTMLInputElement;
    fireEvent.change(input, { target: { value: 'https://custom.example.com/cb' } });
    expect(onChange).toHaveBeenCalledWith('https://custom.example.com/cb');

    await user.click(screen.getByRole('button', { name: '全局默认' }));
    expect(onChange).toHaveBeenCalledWith('https://global.example.com/api/oauth/callback');

    await user.click(screen.getByRole('button', { name: '当前域名' }));
    expect(onChange).toHaveBeenCalledWith(`${window.location.origin}/api/oauth/callback`);

    await user.click(screen.getByRole('button', { name: '桌面端 (127.0.0.1)' }));
    expect(onChange).toHaveBeenCalledWith(DESKTOP_REDIRECT_URI);
  });
});
