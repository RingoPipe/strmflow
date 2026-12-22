export function TemplateSyntaxHelp({ id }: { id?: string }) {
  return (
    <div
      id={id}
      className="border-b border-border-subtle bg-surface-subtle/60 px-4 py-2.5 text-[11.5px] leading-relaxed text-ink-secondary sm:px-5"
    >
      <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
        <div>
          <div className="font-semibold text-ink-primary mb-0.5">条件与变量语法</div>
          <div>
            使用 <code>{'{{变量名}}'}</code> 输出参数（普通变量自动 HTML 转义，带 <code>_html</code>{' '}
            后缀变量直接输出结构）；条件判断支持嵌套{' '}
            <code>{'{{#if 变量}}...{{else}}...{{/if}}'}</code>。
          </div>
        </div>
        <div>
          <div className="font-semibold text-ink-primary mb-0.5">Rich Message 全量元素</div>
          <div>
            支持全部 Bot API 10.1+ 元素：<code>&lt;p&gt;</code>、<code>&lt;h1&gt;–&lt;h6&gt;</code>
            、<code>&lt;table bordered striped compact&gt;</code>（含 <code>colspan</code>）、
            <code>&lt;details&gt;/&lt;summary&gt;</code>、
            <code>&lt;pre&gt;&lt;code class=&quot;language-diff&quot;&gt;</code>、
            <code>&lt;mark&gt;</code>、<code>&lt;tg-spoiler&gt;</code>、<code>&lt;tg-time&gt;</code>
            、<code>&lt;tg-button-row&gt;</code>、<code>&lt;blockquote&gt;</code>、
            <code>&lt;footer&gt;</code>。
          </div>
        </div>
        <div>
          <div className="font-semibold text-ink-primary mb-0.5">手机端防折行技巧</div>
          <div>
            表格左列图标与文字间使用不间断空格 <code>\u00A0</code>
            （工具栏插入的表格已自带），避免窄屏折成两行；单格 <code>
              &lt;td&gt;
            </code> 内不可嵌套 <code>&lt;p&gt;</code>/<code>&lt;table&gt;</code> 等块级标签。
          </div>
        </div>
      </div>
    </div>
  );
}
