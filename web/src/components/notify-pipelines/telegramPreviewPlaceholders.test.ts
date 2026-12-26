import { describe, expect, it } from 'vitest';
import {
  FRIEREN_BACKDROP_DATA_URI,
  FRIEREN_POSTER_DATA_URI,
  SUZUME_BACKDROP_DATA_URI,
  SUZUME_POSTER_DATA_URI,
} from './telegramPreviewPlaceholders';

const SVG_PREFIX = 'data:image/svg+xml;charset=UTF-8,';

function decodeSvg(uri: string): string {
  expect(uri.startsWith(SVG_PREFIX)).toBe(true);
  return decodeURIComponent(uri.slice(SVG_PREFIX.length));
}

describe('telegramPreviewPlaceholders', () => {
  it('encodes 16:9 backdrop SVG placeholders with valid markup and localized titles', () => {
    const frieren = decodeSvg(FRIEREN_BACKDROP_DATA_URI);
    const suzume = decodeSvg(SUZUME_BACKDROP_DATA_URI);

    expect(frieren).toContain('viewBox="0 0 1280 720"');
    expect(frieren).toContain('BACKDROP');
    expect(frieren).toContain('葬送的芙莉莲');
    expect(frieren.endsWith('</svg>')).toBe(true);

    expect(suzume).toContain('viewBox="0 0 1280 720"');
    expect(suzume).toContain('BACKDROP');
    expect(suzume).toContain('铃芽之旅');
    expect(suzume.endsWith('</svg>')).toBe(true);
  });

  it('encodes 2:3 poster SVG placeholders with valid markup and localized titles', () => {
    const frieren = decodeSvg(FRIEREN_POSTER_DATA_URI);
    const suzume = decodeSvg(SUZUME_POSTER_DATA_URI);

    expect(frieren).toContain('viewBox="0 0 780 1170"');
    expect(frieren).toContain('POSTER');
    expect(frieren).toContain('葬送的芙莉莲');
    expect(frieren.endsWith('</svg>')).toBe(true);

    expect(suzume).toContain('viewBox="0 0 780 1170"');
    expect(suzume).toContain('POSTER');
    expect(suzume).toContain('铃芽之旅');
    expect(suzume.endsWith('</svg>')).toBe(true);
  });
});
