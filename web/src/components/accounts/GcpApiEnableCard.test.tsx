import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { GcpApiEnableCard } from './GcpApiEnableCard';
import {
  GCP_REQUIRED_APIS,
  extractDisabledApiFromError,
  extractGcpProjectFromClientOrError,
  isGcpApiDisabledError,
} from './gcpApiHelpers';

describe('GcpApiEnableCard helpers and component', () => {
  it('extracts GCP project numbers, disabled APIs, and classifies disabled API errors', () => {
    expect(
      extractGcpProjectFromClientOrError(
        'Visit https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=123456789',
        '999999-abc.apps.googleusercontent.com'
      )
    ).toBe('123456789');
    expect(
      extractGcpProjectFromClientOrError(
        'no project in error',
        '  987654321-xyz_1.apps.googleusercontent.com '
      )
    ).toBe('987654321');
    expect(extractGcpProjectFromClientOrError('plain error', 'invalid-client')).toBe('');

    expect(
      extractDisabledApiFromError(
        'https://console.developers.google.com/apis/api/IAM.GoogleApis.com/overview?project=123'
      )
    ).toBe('iam.googleapis.com');
    expect(extractDisabledApiFromError('no api path')).toBe('');

    expect(isGcpApiDisabledError('Error: SERVICE_DISABLED')).toBe(true);
    expect(isGcpApiDisabledError('尚未启用该 Google Cloud API')).toBe(true);
    expect(
      isGcpApiDisabledError(
        'See https://console.developers.google.com/apis/api/drive.googleapis.com'
      )
    ).toBe(true);
    expect(isGcpApiDisabledError('API has not been used in project 123 before')).toBe(true);
    expect(isGcpApiDisabledError('network timeout')).toBe(false);
  });

  it('starts collapsed in proactive mode, toggles expansion, and falls back to library URLs', async () => {
    const user = userEvent.setup();
    render(<GcpApiEnableCard mode="proactive" highlightOrgGroup={false} />);

    expect(screen.getByText('宿主 GCP 项目 API 检查')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /IAM API/ })).not.toBeInTheDocument();
    expect(screen.getByText('IAM API').closest('[data-state]')).toHaveAttribute(
      'data-state',
      'closed'
    );
    expect(screen.getByText('IAM API').closest('[data-state]')).toHaveAttribute('inert');

    await user.click(screen.getByRole('button', { name: /宿主 GCP 项目 API 检查/ }));

    expect(screen.getByText('IAM API')).toBeInTheDocument();
    expect(screen.getByText('群组可选')).toBeInTheDocument();
    expect(screen.getAllByRole('link')).toHaveLength(GCP_REQUIRED_APIS.length);

    const iamLink = screen.getByRole('link', { name: /IAM API/ });
    expect(iamLink).toHaveAttribute(
      'href',
      'https://console.developers.google.com/apis/library/iam.googleapis.com'
    );
    for (const link of screen.getAllByRole('link')) {
      expect(link).toHaveAttribute('target', '_blank');
      expect(link).toHaveAttribute('rel', 'noopener noreferrer');
    }
  });

  it('renders expanded in error mode with project-scoped links, failed API badge, dismiss, and retry', async () => {
    const user = userEvent.setup();
    const onRetry = vi.fn();
    const onDismiss = vi.fn();
    const errorText =
      'SERVICE_DISABLED: https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=555666777';

    const { rerender } = render(
      <GcpApiEnableCard
        mode="error"
        errorText={errorText}
        highlightOrgGroup={true}
        onRetry={onRetry}
        retrying={false}
        onDismiss={onDismiss}
      />
    );

    expect(screen.getByText('宿主 GCP 项目（555666777）尚未启用所需 API')).toBeInTheDocument();
    expect(screen.getByText('本次缺失')).toBeInTheDocument();
    expect(screen.getByText('群组必开')).toBeInTheDocument();

    const iamLink = screen.getByRole('link', { name: /IAM API/ });
    expect(iamLink).toHaveAttribute(
      'href',
      'https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=555666777'
    );

    await user.click(screen.getByRole('button', { name: '收起' }));
    expect(onDismiss).toHaveBeenCalledTimes(1);

    const retryBtn = screen.getByRole('button', { name: /我已开启，重新读取 GCP 项目/ });
    await user.click(retryBtn);
    expect(onRetry).toHaveBeenCalledTimes(1);

    rerender(
      <GcpApiEnableCard mode="error" errorText={errorText} onRetry={onRetry} retrying={true} />
    );
    const retryingBtn = screen.getByRole('button', { name: /我已开启，重新读取 GCP 项目/ });
    expect(retryingBtn).toBeDisabled();
    expect(retryingBtn).toHaveAttribute('aria-busy', 'true');
  });

  it('announces error mode via role=alert without project number and passes axe-core', async () => {
    const { container } = render(
      <GcpApiEnableCard mode="error" errorText="SERVICE_DISABLED" onRetry={vi.fn()} />
    );

    const alertCard = screen.getByRole('alert');
    expect(alertCard).toHaveTextContent('宿主 GCP 项目尚未启用所需 API');
    expect(
      (await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations
    ).toEqual([]);
  });
});
