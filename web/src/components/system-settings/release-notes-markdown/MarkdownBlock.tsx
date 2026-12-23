import { ScrollableRegion } from '../../ui/ScrollableRegion';
import type { MarkdownBlockNode } from './blockParser';
import { InlineMarkdown } from './InlineMarkdown';

export function MarkdownBlock({ block }: { block: MarkdownBlockNode }) {
  switch (block.type) {
    case 'code':
      return (
        <ScrollableRegion
          as="pre"
          role="group"
          label="版本更新代码块"
          className="overflow-x-auto rounded border border-border-subtle bg-surface-terminal p-2 font-mono text-[11px] text-ink-primary leading-relaxed"
        >
          <code>{block.content}</code>
        </ScrollableRegion>
      );
    case 'heading':
      return (
        <div
          className={`font-semibold text-ink-primary ${
            block.level <= 2 ? 'text-xs pt-1' : 'text-[11.5px] pt-1'
          }`}
        >
          <InlineMarkdown text={block.content} />
        </div>
      );
    case 'ul':
      return (
        <ul className="list-disc pl-4 space-y-1 text-[11.5px] leading-relaxed text-ink-secondary">
          {block.items.map((item, idx) => (
            <li key={idx}>
              <InlineMarkdown text={item} />
            </li>
          ))}
        </ul>
      );
    case 'ol':
      return (
        <ol className="list-decimal pl-4 space-y-1 text-[11.5px] leading-relaxed text-ink-secondary">
          {block.items.map((item, idx) => (
            <li key={idx}>
              <InlineMarkdown text={item} />
            </li>
          ))}
        </ol>
      );
    case 'paragraph':
      return (
        <p className="text-[11.5px] leading-relaxed text-ink-secondary">
          <InlineMarkdown text={block.content} />
        </p>
      );
  }
}
