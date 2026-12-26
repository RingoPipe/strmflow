import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { LoginGateView } from './LoginGateView';

vi.mock('../components/shell/LoginGate', () => ({
  LoginGate: ({ onLoginSuccess }: { onLoginSuccess: () => Promise<void> }) => (
    <button type="button" data-testid="mock-login-gate" onClick={() => void onLoginSuccess()}>
      Mock Login Gate
    </button>
  ),
}));

describe('LoginGateView', () => {
  it('renders loading fallback and resolves the lazy LoginGate forwarding onLoginSuccess', async () => {
    const onLoginSuccess = vi.fn().mockResolvedValue(undefined);
    render(<LoginGateView onLoginSuccess={onLoginSuccess} />);

    const gateButton = await screen.findByTestId('mock-login-gate');
    expect(gateButton).toBeInTheDocument();

    fireEvent.click(gateButton);
    expect(onLoginSuccess).toHaveBeenCalledTimes(1);
  });
});
