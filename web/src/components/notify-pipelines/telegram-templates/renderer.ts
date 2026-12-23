function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

const RAW_HTML_VARS = new Set([
  'details_html',
  'details_rich_html',
  'details_rich_table_html',
  'changes_diff_html',
  'quality_html',
  'video_specs_html',
  'media_specs_html',
  'timestamp_html',
  'tg_time',
  'poster_html',
  'title_link_html',
  'alert_table_html',
]);

export function resolveIfBlocks(template: string, vars: Record<string, string>): string {
  const evalRange = (src: string): string => {
    let out = '';
    let pos = 0;
    while (pos < src.length) {
      const openIdx = src.indexOf('{{#if ', pos);
      if (openIdx === -1) {
        out += src.slice(pos);
        break;
      }
      out += src.slice(pos, openIdx);
      const headEnd = src.indexOf('}}', openIdx);
      if (headEnd === -1) {
        out += src.slice(openIdx);
        break;
      }
      const varName = src.slice(openIdx + 6, headEnd).trim();
      const bodyStart = headEnd + 2;

      let depth = 1;
      let scan = bodyStart;
      let elseStart = -1;
      let elseEnd = -1;
      let closeStart = -1;
      let closeEnd = -1;

      while (scan < src.length) {
        const tokIdx = src.indexOf('{{', scan);
        if (tokIdx === -1) break;
        const tokEndIdx = src.indexOf('}}', tokIdx + 2);
        if (tokEndIdx === -1) break;
        const tokEnd = tokEndIdx + 2;
        const inner = src.slice(tokIdx + 2, tokEndIdx).trim();
        if (inner.startsWith('#if ')) {
          depth += 1;
        } else if (inner === 'else' && depth === 1 && elseStart === -1) {
          elseStart = tokIdx;
          elseEnd = tokEnd;
        } else if (inner === '/if') {
          depth -= 1;
          if (depth === 0) {
            closeStart = tokIdx;
            closeEnd = tokEnd;
            break;
          }
        }
        scan = tokEnd;
      }

      if (closeStart === -1) {
        out += src.slice(openIdx);
        break;
      }

      const truthy = Boolean(vars[varName]?.trim());
      const chosen =
        elseStart !== -1
          ? truthy
            ? src.slice(bodyStart, elseStart)
            : src.slice(elseEnd, closeStart)
          : truthy
            ? src.slice(bodyStart, closeStart)
            : '';

      out += evalRange(chosen);
      pos = closeEnd;
    }
    return out;
  };
  return evalRange(template);
}

export function renderTelegramTemplateWithVars(
  template: string,
  vars: Record<string, string>
): string {
  const resolved = resolveIfBlocks(template, vars).replace(
    /\{\{\s*([a-zA-Z0-9_]+)\s*\}\}/g,
    (_m, key: string) => {
      const val = vars[key];
      if (!val) return '';
      return RAW_HTML_VARS.has(key) ? val : escapeHtml(val);
    }
  );
  return resolved.replace(/\n{3,}/g, '\n\n').trim();
}

export function interpolateRawVars(tpl: string, vars: Record<string, string>): string {
  return tpl.replace(/\{\{\s*([a-zA-Z0-9_]+)\s*\}\}/g, (_m, key: string) => vars[key] ?? '');
}
