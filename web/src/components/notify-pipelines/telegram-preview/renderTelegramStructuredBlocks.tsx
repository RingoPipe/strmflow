import type { ReactNode } from 'react';
import { ArrowUpRight } from 'lucide-react';
import { InteractiveDetails } from './previewBlocks';
import { getInlineButtonClass, type RenderCtx, type RenderDomNodeFn } from './telegramDomHelpers';

export function renderDetailsElement(
  el: Element,
  key: string,
  ctx: RenderCtx,
  renderNode: RenderDomNodeFn
): ReactNode {
  let summaryNode: ReactNode = '展开详情';
  const bodyNodes: ReactNode[] = [];
  el.childNodes.forEach((child, idx) => {
    if (child.nodeType === 1 && (child as Element).tagName.toLowerCase() === 'summary') {
      const sKids: ReactNode[] = [];
      child.childNodes.forEach((sc, sIdx) => {
        const r = renderNode(sc, `${key}-sum-${sIdx}`, ctx, false);
        if (r !== null && r !== undefined) sKids.push(r);
      });
      summaryNode = sKids.length > 0 ? sKids : '展开详情';
    } else {
      const r = renderNode(child, `${key}-det-${idx}`, ctx, true);
      if (r !== null && r !== undefined && r !== ' ') bodyNodes.push(r);
    }
  });
  return (
    <InteractiveDetails key={key} summary={summaryNode} defaultOpen isDark={ctx.isDark}>
      {bodyNodes}
    </InteractiveDetails>
  );
}

export function renderTableElement(
  el: Element,
  key: string,
  ctx: RenderCtx,
  renderNode: RenderDomNodeFn
): ReactNode {
  const bordered = el.hasAttribute('bordered') || el.hasAttribute('border');
  const striped = el.hasAttribute('striped');
  const compactTbl = el.hasAttribute('compact');
  const rowEls = Array.from(el.querySelectorAll('tr'));
  const wrapperBorder = ctx.isDark
    ? bordered
      ? 'border-white/[0.10]'
      : 'border-white/[0.06]'
    : bordered
      ? 'border-slate-900/[0.10]'
      : 'border-slate-900/[0.06]';

  return (
    <div key={key} className={`overflow-x-auto rounded-lg border ${wrapperBorder}`}>
      <table className="w-full border-collapse text-[12px] leading-snug">
        <tbody>
          {rowEls.map((tr, rIdx) => {
            const cells = Array.from(tr.children).filter((c) => {
              const ct = c.tagName.toLowerCase();
              return ct === 'td' || ct === 'th';
            });
            const isLastRow = rIdx === rowEls.length - 1;
            const stripeCls =
              striped && rIdx % 2 === 0
                ? ctx.isDark
                  ? 'bg-white/[0.03]'
                  : 'bg-slate-900/[0.025]'
                : '';
            return (
              <tr key={rIdx} className={stripeCls}>
                {cells.map((cell, cIdx) => {
                  const isHeader = cell.tagName.toLowerCase() === 'th';
                  const colSpan = Number(cell.getAttribute('colspan') || '1') || 1;
                  const rowSpan = Number(cell.getAttribute('rowspan') || '1') || 1;
                  const isLabelCol = !isHeader && cells.length >= 2 && cIdx % 2 === 0;
                  const padCls = compactTbl ? 'px-2.5 py-1.5' : 'px-3 py-2';
                  const borderCls =
                    !isLastRow && bordered
                      ? ctx.isDark
                        ? 'border-b border-white/[0.07]'
                        : 'border-b border-slate-900/[0.07]'
                      : '';
                  const cellKids: ReactNode[] = [];
                  cell.childNodes.forEach((cc, ccIdx) => {
                    const r = renderNode(cc, `${key}-r${rIdx}-c${cIdx}-${ccIdx}`, ctx, false);
                    if (r !== null && r !== undefined) cellKids.push(r);
                  });
                  const Tag = isHeader ? 'th' : 'td';
                  const toneCls = isHeader
                    ? ctx.isDark
                      ? 'bg-white/[0.05] text-left font-medium text-slate-300'
                      : 'bg-slate-100/90 text-left font-medium text-slate-600'
                    : isLabelCol
                      ? `w-[1%] whitespace-nowrap pr-3 ${
                          ctx.isDark ? 'text-[#8ea5bc]' : 'text-slate-500'
                        }`
                      : `break-words ${ctx.isDark ? 'text-slate-100' : 'text-slate-800'}`;
                  return (
                    <Tag
                      key={cIdx}
                      colSpan={colSpan}
                      rowSpan={rowSpan}
                      className={`${padCls} ${borderCls} align-middle ${toneCls}`}
                    >
                      {cellKids}
                    </Tag>
                  );
                })}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

export function renderListElement(
  el: Element,
  tag: 'ul' | 'ol',
  key: string,
  ctx: RenderCtx,
  renderNode: RenderDomNodeFn
): ReactNode {
  const ListTag = tag === 'ol' ? 'ol' : 'ul';
  const liEls = Array.from(el.children).filter((c) => c.tagName.toLowerCase() === 'li');
  return (
    <ListTag
      key={key}
      className={`${tag === 'ol' ? 'list-decimal' : 'list-disc'} pl-4 space-y-0.5 text-[12px]`}
    >
      {liEls.map((li, idx) => {
        const kids: ReactNode[] = [];
        li.childNodes.forEach((c, cIdx) => {
          const r = renderNode(c, `${key}-li${idx}-${cIdx}`, ctx, false);
          if (r !== null && r !== undefined) kids.push(r);
        });
        return (
          <li key={idx} className="break-words">
            {kids}
          </li>
        );
      })}
    </ListTag>
  );
}

export function renderButtonRowElement(el: Element, key: string, ctx: RenderCtx): ReactNode {
  const btns = Array.from(el.querySelectorAll('tg-button'));
  if (btns.length === 0) return null;
  return (
    <div
      key={key}
      className="grid gap-1.5 pt-1"
      style={{
        gridTemplateColumns: `repeat(${Math.min(btns.length, 4)}, minmax(0, 1fr))`,
      }}
    >
      {btns.map((btn, idx) => {
        const style = (btn.getAttribute('style') || '').toLowerCase();
        const hasUrl = Boolean(btn.getAttribute('url'));
        const cls = getInlineButtonClass(style, ctx.isDark);
        return (
          <div
            key={idx}
            className={`relative rounded-lg px-2.5 py-1.5 text-center text-[11.5px] font-medium ${cls}`}
          >
            <span>{(btn.textContent || '').trim()}</span>
            {hasUrl && (
              <ArrowUpRight
                className="absolute right-1.5 top-1.5 h-2.5 w-2.5 opacity-60"
                aria-hidden="true"
              />
            )}
          </div>
        );
      })}
    </div>
  );
}
