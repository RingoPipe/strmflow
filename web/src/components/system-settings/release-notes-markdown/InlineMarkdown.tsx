import { Fragment } from 'react';
import { parseInlineTokens } from './inlineParser';

export function InlineMarkdown({ text }: { text: string }) {
  const tokens = parseInlineTokens(text);

  return (
    <>
      {tokens.map((token, idx) => {
        switch (token.type) {
          case 'code':
            return (
              <code
                key={`c-${idx}`}
                className="rounded bg-surface-subtle px-1 py-0.5 font-mono text-[11px] text-slate-800 dark:text-zinc-200"
              >
                {token.value}
              </code>
            );
          case 'strong':
            return (
              <strong key={`b-${idx}`} className="font-semibold text-ink-primary">
                {token.value}
              </strong>
            );
          case 'link':
            return (
              <a
                key={`a-${idx}`}
                href={token.href}
                target="_blank"
                rel="noreferrer"
                className="text-ink-info hover:underline"
              >
                {token.label}
              </a>
            );
          case 'text':
            return <Fragment key={`t-${idx}`}>{token.value}</Fragment>;
        }
      })}
    </>
  );
}
