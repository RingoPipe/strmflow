export interface ToolbarAction {
  key: string;
  label: string;
  title: string;
  wrap?: [string, string];
  insert?: string;
  richOnly?: boolean;
}

export const TOOLBAR_ACTIONS: ToolbarAction[] = [
  { key: 'b', label: 'B', title: '加粗 <b>...</b>', wrap: ['<b>', '</b>'] },
  { key: 'i', label: 'I', title: '斜体 <i>...</i>', wrap: ['<i>', '</i>'] },
  { key: 'u', label: 'U', title: '下划线 <u>...</u>', wrap: ['<u>', '</u>'] },
  { key: 's', label: 'S', title: '删除线 <s>...</s>', wrap: ['<s>', '</s>'] },
  { key: 'code', label: '<>', title: '行内代码 <code>...</code>', wrap: ['<code>', '</code>'] },
  {
    key: 'mark',
    label: '亮',
    title: '荧光高亮 <mark>...</mark>',
    wrap: ['<mark>', '</mark>'],
    richOnly: true,
  },
  {
    key: 'spoiler',
    label: '隐',
    title: '隐藏防剧透遮罩 <tg-spoiler>...</tg-spoiler>',
    wrap: ['<tg-spoiler>', '</tg-spoiler>'],
  },
  {
    key: 'a',
    label: '🔗',
    title: '超链接 <a href="...">...</a>',
    wrap: ['<a href="https://example.com">', '</a>'],
  },
  {
    key: 'h3',
    label: 'H3',
    title: '标题 <h3>...</h3>（任意 Telegram 标题级均可使用）',
    wrap: ['<h3>', '</h3>'],
    richOnly: true,
  },
  { key: 'p', label: 'P', title: '段落 <p>...</p>', wrap: ['<p>', '</p>'], richOnly: true },
  { key: 'br', label: '↵', title: '换行 <br>', insert: '<br>', richOnly: true },
  { key: 'hr', label: '—', title: '分隔线 <hr/>', insert: '\n<hr/>\n', richOnly: true },
  {
    key: 'quote',
    label: '❝',
    title: '引用块 <blockquote expandable>...</blockquote>',
    wrap: ['<blockquote expandable>', '</blockquote>'],
  },
  {
    key: 'table',
    label: '⊞',
    title: '紧凑双列表格 <table bordered striped compact>（可自由扩展列数）',
    insert:
      '\n<table bordered striped compact>\n<tr><td>⚙️\u00A0字段1</td><td><b>值1</b></td></tr>\n<tr><td>🎞️\u00A0字段2</td><td><code>值2</code></td></tr>\n</table>\n',
    richOnly: true,
  },
  {
    key: 'details',
    label: '⌄',
    title: '可折叠明细 <details><summary>...</summary>...</details>',
    insert: '\n<details><summary>📁 展开详情</summary>\n<p>明细内容</p>\n</details>\n',
    richOnly: true,
  },
  {
    key: 'diff',
    label: '±',
    title: 'Diff 语法高亮代码块',
    insert: '\n<pre><code class="language-diff">+ 新增项\n- 删除项</code></pre>\n',
  },
  {
    key: 'time',
    label: '🕒',
    title: '本地时区时间 <tg-time>',
    insert: '{{timestamp_html}}',
  },
  {
    key: 'btn',
    label: '🔘',
    title: '内置按钮行 <tg-button-row>',
    insert:
      '\n<tg-button-row><tg-button type="url" style="primary" url="https://example.com">打开链接</tg-button></tg-button-row>\n',
    richOnly: true,
  },
  {
    key: 'if',
    label: 'if',
    title: '条件渲染块 {{#if var}}...{{else}}...{{/if}}',
    wrap: ['{{#if rating}}', '{{else}}-{{/if}}'],
  },
];

export function getVisibleToolbarActions(previewCodeTab: 'standard' | 'rich'): ToolbarAction[] {
  return TOOLBAR_ACTIONS.filter((t) => previewCodeTab === 'rich' || !t.richOnly);
}
