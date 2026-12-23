// Tree-list streams (`files.list`)
export function recommendedTreeStreamCap(nAccounts: number, nProjects: number): number {
  const n = Math.max(1, nAccounts);
  const p = Math.max(1, nProjects);
  if (n <= 1) return 16;
  return Math.min(512, Math.min(p * 200, Math.max(16, n * 8)));
}

export function hardTreeStreamCap(nAccounts: number): number {
  return nAccounts <= 1 ? 36 : 512;
}

// Metadata download streams (`alt=media`)
export function recommendedMetaDownloadStreamCap(nAccounts: number, nProjects: number): number {
  const n = Math.max(1, nAccounts);
  const p = Math.max(1, nProjects);
  if (n <= 1) return 24;
  return Math.min(256, Math.min(p * 128, Math.max(24, n * 8)));
}

export function hardMetaDownloadStreamCap(nAccounts: number): number {
  return nAccounts <= 1 ? 48 : 320;
}

export function autoMetaDownloadStreams(
  nAccounts: number,
  nProjects: number,
  isLocalMount: boolean,
  capOverride = 0
): number {
  if (isLocalMount) return 4;
  const hard = hardMetaDownloadStreamCap(nAccounts);
  const cap =
    capOverride > 0
      ? Math.max(1, Math.min(capOverride, hard))
      : recommendedMetaDownloadStreamCap(nAccounts, nProjects);
  const base =
    nAccounts <= 1
      ? 16
      : nAccounts <= 10
        ? Math.min(48, nAccounts * 6)
        : Math.min(96, nAccounts * 4);
  return Math.max(1, Math.min(base, cap));
}

// Cloud write / mutation streams (upload / dedupe / FM batch write)
export function recommendedCloudWriteStreamCap(nWritable: number): number {
  if (nWritable <= 1) return 6;
  return Math.min(12, 4 + nWritable * 2);
}

export function hardCloudWriteStreamCap(nWritable: number): number {
  return nWritable <= 1 ? 8 : 16;
}

export function autoCloudWriteStreams(nWritable: number, capOverride = 0): number {
  const hard = hardCloudWriteStreamCap(nWritable);
  const cap =
    capOverride > 0
      ? Math.max(1, Math.min(capOverride, hard))
      : recommendedCloudWriteStreamCap(nWritable);
  const base = nWritable <= 1 ? 4 : nWritable <= 3 ? 6 : 8;
  return Math.max(1, Math.min(base, cap));
}

export function formatPerAccountLoad(streams: number, nAccounts: number): string {
  const n = Math.max(1, nAccounts);
  const ratio = streams / n;
  return Number.isInteger(ratio) ? `${ratio} 流/号` : `${ratio.toFixed(1)} 流/号`;
}
