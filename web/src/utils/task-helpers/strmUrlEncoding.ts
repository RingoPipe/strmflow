const PATH_SEGMENT_ENCODE_BYTES = new Set<number>([
  0x20, 0x22, 0x23, 0x25, 0x3c, 0x3e, 0x3f, 0x60, 0x7b, 0x7d, 0x5b, 0x5d,
]);

export const CD2_FULL_ENCODE_BYTES = new Set<number>([
  ...PATH_SEGMENT_ENCODE_BYTES,
  0x2f,
  0x3a,
  0x40,
  0x26,
  0x3d,
  0x2b,
  0x24,
  0x2c,
  0x3b,
]);

const UTF8_ENCODER = new TextEncoder();

export function percentEncodeWithSet(input: string, extraEncodeBytes: Set<number>): string {
  const bytes = UTF8_ENCODER.encode(input);
  let out = '';
  for (const byte of bytes) {
    if (byte <= 0x1f || byte >= 0x7f || extraEncodeBytes.has(byte)) {
      out += `%${byte.toString(16).toUpperCase().padStart(2, '0')}`;
    } else {
      out += String.fromCharCode(byte);
    }
  }
  return out;
}

export function encodeUrlPathPreservingSlashes(path: string): string {
  const normalized = path.replace(/\\/g, '/');
  const leading = normalized.startsWith('/');
  const encodedParts = normalized
    .split('/')
    .filter((seg) => seg.length > 0)
    .map((seg) => percentEncodeWithSet(seg, PATH_SEGMENT_ENCODE_BYTES));
  return leading ? `/${encodedParts.join('/')}` : encodedParts.join('/');
}
