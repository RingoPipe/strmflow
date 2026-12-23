import type { BatchRenameMode } from '../useBatchRename';

export const BATCH_RENAME_TABS: Array<{ key: BatchRenameMode; label: string }> = [
  { key: 'episode', label: '剧集格式化' },
  { key: 'template', label: '积木模板' },
  { key: 'replace', label: '查找替换 / 正则' },
  { key: 'affix', label: '前后缀与裁剪' },
  { key: 'sequence', label: '序号重排' },
];
