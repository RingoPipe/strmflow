import type { ReactNode } from 'react';

const TOKEN_RE =
  /(\{\{\s*(?:#if\s+[a-zA-Z0-9_]+|else|\/if)\s*\}\}|\{\{\s*[a-zA-Z0-9_]+\s*\}\}|<\/?[a-zA-Z][a-zA-Z0-9-]*(?:\s+[^<>]*)?\/?>)/g;

const ATTR_RE = /([a-zA-Z_:][a-zA-Z0-9_.:-]*)(?:\s*=\s*("[^"]*"|'[^']*'|[^\s"'=<>`]+))?/g;

function highlightTag(tagText: string, keyPrefix: string): ReactNode {
  const m = /^(<\/?)([a-zA-Z][a-zA-Z0-9-]*)([\s\S]*?)(\/?>)$/.exec(tagText);
  if (!m) {
    return (
      <span key={keyPrefix} className="text-sky-700 dark:text-sky-400">
        {tagText}
      </span>
    );
  }
  const [, openDelim, tagName, attrChunk, closeDelim] = m;
  const parts: ReactNode[] = [
    <span key={`${keyPrefix}-o`} className="text-slate-600 dark:text-slate-400">
      {openDelim}
    </span>,
    <span key={`${keyPrefix}-n`} className="text-sky-700 dark:text-sky-400 font-medium">
      {tagName}
    </span>,
  ];

  if (attrChunk) {
    ATTR_RE.lastIndex = 0;
    let last = 0;
    let idx = 0;
    let am = ATTR_RE.exec(attrChunk);
    while (am !== null) {
      if (am.index > last) {
        parts.push(attrChunk.slice(last, am.index));
      }
      parts.push(
        <span key={`${keyPrefix}-a-${idx}`} className="text-violet-600 dark:text-violet-300">
          {am[1]}
        </span>
      );
      if (am[2] !== undefined) {
        const eqIdx = am[0].indexOf('=');
        const valStart = am[0].indexOf(am[2], eqIdx + 1);
        parts.push(am[0].slice(am[1].length, valStart));
        parts.push(
          <span key={`${keyPrefix}-v-${idx}`} className="text-emerald-700 dark:text-emerald-300">
            {am[2]}
          </span>
        );
      }
      last = am.index + am[0].length;
      idx += 1;
      am = ATTR_RE.exec(attrChunk);
    }
    if (last < attrChunk.length) {
      parts.push(attrChunk.slice(last));
    }
  }

  parts.push(
    <span key={`${keyPrefix}-c`} className="text-slate-600 dark:text-slate-400">
      {closeDelim}
    </span>
  );
  return <span key={keyPrefix}>{parts}</span>;
}

export function highlightTelegramTemplate(source: string): ReactNode[] {
  if (!source) return [''];
  TOKEN_RE.lastIndex = 0;
  const nodes: ReactNode[] = [];
  let last = 0;
  let idx = 0;
  let m = TOKEN_RE.exec(source);
  while (m !== null) {
    if (m.index > last) {
      nodes.push(source.slice(last, m.index));
    }
    const tok = m[0];
    if (tok.startsWith('{{')) {
      const inner = tok.slice(2, -2).trim();
      const isCtrl = inner.startsWith('#if ') || inner === 'else' || inner === '/if';
      nodes.push(
        <span
          key={`t-${idx}`}
          className={
            isCtrl
              ? 'text-fuchsia-700 dark:text-fuchsia-400 font-medium'
              : 'text-amber-700 dark:text-amber-300 font-medium'
          }
        >
          {tok}
        </span>
      );
    } else {
      nodes.push(highlightTag(tok, `h-${idx}`));
    }
    last = m.index + tok.length;
    idx += 1;
    m = TOKEN_RE.exec(source);
  }
  if (last < source.length) {
    nodes.push(source.slice(last));
  }
  return nodes;
}
