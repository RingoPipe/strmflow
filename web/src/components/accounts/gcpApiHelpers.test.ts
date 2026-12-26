import { describe, expect, it } from 'vitest';
import {
  GCP_REQUIRED_APIS,
  extractDisabledApiFromError,
  extractGcpProjectFromClientOrError,
  isGcpApiDisabledError,
  toSafeHttpUrl,
} from './gcpApiHelpers';

describe('gcpApiHelpers', () => {
  it('defines all required and optional GCP APIs', () => {
    expect(GCP_REQUIRED_APIS.map((api) => api.id)).toEqual([
      'cloudresourcemanager.googleapis.com',
      'iam.googleapis.com',
      'serviceusage.googleapis.com',
      'drive.googleapis.com',
      'cloudidentity.googleapis.com',
    ]);
    expect(GCP_REQUIRED_APIS.filter((api) => api.optionalForOrg)).toHaveLength(1);
  });

  describe('extractGcpProjectFromClientOrError', () => {
    it('extracts project ID from error URL query parameters', () => {
      expect(
        extractGcpProjectFromClientOrError(
          'Visit https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=my_proj-123'
        )
      ).toBe('my_proj-123');

      expect(
        extractGcpProjectFromClientOrError(
          'https://console.cloud.google.com/apis/library?hl=zh&project=9876543210'
        )
      ).toBe('9876543210');
    });

    it('falls back to numeric project prefix from OAuth client ID', () => {
      expect(
        extractGcpProjectFromClientOrError(
          'generic error without url',
          '  123456789012-abcDEF_123.APPS.GOOGLEUSERCONTENT.COM  '
        )
      ).toBe('123456789012');
    });

    it('prefers project ID in error text over client ID when both are present', () => {
      expect(
        extractGcpProjectFromClientOrError(
          'https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=from-error',
          '111222333-xyz.apps.googleusercontent.com'
        )
      ).toBe('from-error');
    });

    it('returns empty string when neither input contains a valid project identifier', () => {
      expect(extractGcpProjectFromClientOrError()).toBe('');
      expect(extractGcpProjectFromClientOrError('permission denied', 'not-a-client-id')).toBe('');
    });
  });

  describe('extractDisabledApiFromError', () => {
    it('extracts and lowercases disabled API service name from Google console URLs', () => {
      expect(
        extractDisabledApiFromError(
          'Enable at https://console.developers.google.com/apis/api/IAM.GoogleApis.com/overview?project=123'
        )
      ).toBe('iam.googleapis.com');
    });

    it('returns empty string when no API path is found', () => {
      expect(extractDisabledApiFromError()).toBe('');
      expect(extractDisabledApiFromError('SERVICE_DISABLED without url')).toBe('');
    });
  });

  describe('isGcpApiDisabledError', () => {
    it('matches all known GCP disabled API error signatures case-insensitively', () => {
      expect(isGcpApiDisabledError('Error: SERVICE_DISABLED')).toBe(true);
      expect(isGcpApiDisabledError('尚未启用该 Google Cloud API，请先开启')).toBe(true);
      expect(
        isGcpApiDisabledError(
          'https://CONSOLE.DEVELOPERS.GOOGLE.COM/apis/api/drive.googleapis.com/overview'
        )
      ).toBe(true);
      expect(isGcpApiDisabledError('IAM API has not been used in project 12345 before')).toBe(true);
    });

    it('returns false for empty or unrelated errors', () => {
      expect(isGcpApiDisabledError()).toBe(false);
      expect(isGcpApiDisabledError('')).toBe(false);
      expect(isGcpApiDisabledError('network timeout')).toBe(false);
    });
  });

  describe('toSafeHttpUrl', () => {
    it('accepts http and https URLs and trims surrounding whitespace', () => {
      expect(toSafeHttpUrl('  https://groups.google.com/g/team/members  ')).toBe(
        'https://groups.google.com/g/team/members'
      );
      expect(toSafeHttpUrl('http://localhost:8080/callback')).toBe(
        'http://localhost:8080/callback'
      );
    });

    it('rejects non-http protocols, embedded credentials, control chars, whitespace, triple-slash, malformed URLs, and empty values', () => {
      expect(toSafeHttpUrl('javascript:alert(1)')).toBe('');
      expect(toSafeHttpUrl('data:text/html,<script>alert(1)</script>')).toBe('');
      expect(toSafeHttpUrl('https://user:pass@groups.google.com/g/team')).toBe('');
      expect(toSafeHttpUrl('https://user@groups.google.com/g/team')).toBe('');
      expect(toSafeHttpUrl('https://groups.google.com/g/\r\nteam')).toBe('');
      expect(toSafeHttpUrl('https://groups.google.com/g/\tteam')).toBe('');
      expect(toSafeHttpUrl('https://groups.google.com/g/\x00team')).toBe('');
      expect(toSafeHttpUrl('https://groups.google.com/g/\x7fteam')).toBe('');
      expect(toSafeHttpUrl('https://groups.google.com/g/my team')).toBe('');
      expect(toSafeHttpUrl('https:///evil.com')).toBe('');
      expect(toSafeHttpUrl('http:///evil.com')).toBe('');
      expect(toSafeHttpUrl('https://\\evil.com')).toBe('');
      expect(toSafeHttpUrl('not a url')).toBe('');
      expect(toSafeHttpUrl('')).toBe('');
      expect(toSafeHttpUrl(null)).toBe('');
      expect(toSafeHttpUrl(undefined)).toBe('');
    });
  });
});
