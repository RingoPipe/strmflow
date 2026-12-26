import { ScrollableRegion } from '../ui/ScrollableRegion';
import { parseMarkdownBlocks } from './release-notes-markdown/blockParser';
import { MarkdownBlock } from './release-notes-markdown/MarkdownBlock';

export function ReleaseNotesMarkdown({ markdown }: { markdown: string }) {
  const blocks = parseMarkdownBlocks(markdown);

  if (blocks.length === 0) {
    return null;
  }

  return (
    <ScrollableRegion
      label="版本更新说明"
      className="max-h-52 overflow-y-auto rounded bg-surface-subtle dark:bg-surface-canvas/60 p-3 space-y-2 break-words"
    >
      {blocks.map((block, idx) => (
        <MarkdownBlock key={`${block.type}-${idx}`} block={block} />
      ))}
    </ScrollableRegion>
  );
}
