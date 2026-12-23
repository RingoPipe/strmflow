import { describe, expect, it } from 'vitest';
import type { FmPreviewResp } from '../../../../types/filemanager';
import {
  canSavePreviewContent,
  formatImageExtLabel,
  getPreviewSkeletonLines,
  getStrmBannerToneClass,
  getTextPreviewRows,
} from './previewEditHelpers';

function makePreview(overrides: Partial<FmPreviewResp> = {}): FmPreviewResp {
  return {
    name: 'movie.nfo',
    path: '/data/movie.nfo',
    preview_kind: 'text',
    ext: '.nfo',
    size: 128,
    editable: true,
    content: 'original',
    ...overrides,
  };
}

describe('previewEditHelpers', () => {
  it('computes canSavePreviewContent based on editability, readOnly flag, and dirty content', () => {
    expect(canSavePreviewContent(null, false, 'edited')).toBe(false);
    expect(canSavePreviewContent(makePreview(), false, 'original')).toBe(false);
    expect(canSavePreviewContent(makePreview(), false, 'edited')).toBe(true);
    expect(canSavePreviewContent(makePreview(), true, 'edited')).toBe(false);
    expect(canSavePreviewContent(makePreview({ editable: false }), false, 'edited')).toBe(false);
  });

  it('returns compact skeleton and textarea row counts for .strm files', () => {
    expect(getPreviewSkeletonLines('.strm')).toBe(5);
    expect(getPreviewSkeletonLines('.nfo')).toBe(10);
    expect(getTextPreviewRows('.strm')).toBe(6);
    expect(getTextPreviewRows('.nfo')).toBe(16);
  });

  it('formats image extension labels without leading dot', () => {
    expect(formatImageExtLabel('.jpg')).toBe('JPG 图片');
    expect(formatImageExtLabel('.webp')).toBe('WEBP 图片');
    expect(formatImageExtLabel('png')).toBe('PNG 图片');
  });

  it('selects semantic tone classes for STRM target existence states', () => {
    expect(getStrmBannerToneClass(true)).toContain('border-border-success');
    expect(getStrmBannerToneClass(false)).toContain('border-border-warning');
    expect(getStrmBannerToneClass(null)).toContain('border-border-default');
    expect(getStrmBannerToneClass(undefined)).toContain('border-border-default');
  });
});
