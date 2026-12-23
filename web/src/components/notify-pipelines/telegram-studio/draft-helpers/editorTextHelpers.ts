export function computeCursorEdit(
  text: string,
  el: HTMLTextAreaElement | null,
  action: { wrap?: [string, string]; insert?: string }
): { next: string; cursorStart?: number; cursorEnd?: number } {
  if (el && typeof el.selectionStart === 'number' && typeof el.selectionEnd === 'number') {
    const start = el.selectionStart;
    const end = el.selectionEnd;
    const selected = text.slice(start, end);
    let replacement = '';
    let cursorStart = start;
    let cursorEnd = start;
    if (action.wrap) {
      const [prefix, suffix] = action.wrap;
      const inner = selected || '内容';
      replacement = `${prefix}${inner}${suffix}`;
      cursorStart = start + prefix.length;
      cursorEnd = cursorStart + inner.length;
    } else if (action.insert) {
      replacement = action.insert;
      cursorStart = start + replacement.length;
      cursorEnd = cursorStart;
    }
    return {
      next: `${text.slice(0, start)}${replacement}${text.slice(end)}`,
      cursorStart,
      cursorEnd,
    };
  }
  if (action.wrap) {
    return { next: `${text}${action.wrap[0]}内容${action.wrap[1]}` };
  }
  return { next: action.insert ? `${text}${action.insert}` : text };
}

export function computeIndentedSelection(
  text: string,
  start: number,
  end: number,
  direction: 'indent' | 'outdent'
): { next: string; nextStart: number; nextEnd: number } | null {
  const lineStart = start === 0 ? 0 : text.lastIndexOf('\n', start - 1) + 1;
  const effectiveEnd = end > start && text[end - 1] === '\n' ? end - 1 : end;
  const lineEndIdx = text.indexOf('\n', effectiveEnd);
  const lineEnd = lineEndIdx === -1 ? text.length : lineEndIdx;
  const lines = text.slice(lineStart, lineEnd).split('\n');

  let firstLineDelta = 0;
  let totalDelta = 0;
  const updatedLines = lines.map((line, idx) => {
    if (direction === 'indent') {
      if (idx === 0) firstLineDelta = 2;
      totalDelta += 2;
      return `  ${line}`;
    }
    const match = /^(?: {1,2}|\t)/.exec(line);
    const removed = match ? match[0].length : 0;
    if (idx === 0) firstLineDelta = -removed;
    totalDelta -= removed;
    return line.slice(removed);
  });

  if (totalDelta === 0) return null;
  const next = `${text.slice(0, lineStart)}${updatedLines.join('\n')}${text.slice(lineEnd)}`;
  const nextStart = Math.max(lineStart, start + firstLineDelta);
  const nextEnd = Math.max(nextStart, end + totalDelta);
  return { next, nextStart, nextEnd };
}

export function computeLineRange(text: string, line: number): [number, number] {
  const lines = text.split('\n');
  const targetIdx = Math.max(0, Math.min(line - 1, lines.length - 1));
  let offset = 0;
  for (let i = 0; i < targetIdx; i++) offset += lines[i].length + 1;
  return [offset, offset + (lines[targetIdx]?.length ?? 0)];
}

export function groupTemplateVariables<T extends { group: string }>(
  variables: T[]
): Array<[string, T[]]> {
  const groups = new Map<string, T[]>();
  for (const v of variables) {
    const list = groups.get(v.group) ?? [];
    list.push(v);
    groups.set(v.group, list);
  }
  return [...groups.entries()];
}
