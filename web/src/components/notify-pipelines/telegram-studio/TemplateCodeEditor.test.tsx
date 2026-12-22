import { createRef } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import {
  TemplateCodeEditor,
  TemplateFormattingToolbar,
  TemplateSyntaxHelp,
} from './TemplateCodeEditor';
import { getVisibleToolbarActions } from './toolbarActions';

describe('TemplateCodeEditor', () => {
  it('handles keyboard indent/outdent shortcuts, scroll sync, and status indicators', () => {
    const onChange = vi.fn();
    const onIndentSelection = vi.fn();
    const editorRef = createRef<HTMLTextAreaElement>();

    const { container, rerender } = render(
      <TemplateCodeEditor
        mode="rich"
        viewMode="split"
        code={'<b>hello</b>\n<i>world</i>'}
        validating={true}
        validationError=""
        activeErrors={[]}
        activeWarnings={[]}
        editorRef={editorRef}
        onChange={onChange}
        onIndentSelection={onIndentSelection}
        onJumpToLine={vi.fn()}
      />
    );

    expect(screen.getByRole('status')).toHaveTextContent('校验中…');

    const textarea = screen.getByLabelText('Rich Message HTML 源码');
    fireEvent.keyDown(textarea, { key: ']', ctrlKey: true });
    expect(onIndentSelection).toHaveBeenCalledWith('indent');

    fireEvent.keyDown(textarea, { key: '[', metaKey: true });
    expect(onIndentSelection).toHaveBeenCalledWith('outdent');

    Object.defineProperty(textarea, 'scrollTop', { value: 44, configurable: true });
    Object.defineProperty(textarea, 'scrollLeft', { value: 12, configurable: true });
    fireEvent.scroll(textarea);
    const highlightPre = container.querySelector('pre');
    expect(highlightPre?.scrollTop).toBe(44);
    expect(highlightPre?.scrollLeft).toBe(12);

    rerender(
      <TemplateCodeEditor
        mode="standard"
        viewMode="code"
        code="<b>ok</b>"
        validating={false}
        validationError="network error"
        activeErrors={[]}
        activeWarnings={[]}
        editorRef={editorRef}
        onChange={onChange}
        onIndentSelection={onIndentSelection}
        onJumpToLine={vi.fn()}
      />
    );

    expect(screen.getByRole('alert')).toHaveTextContent('校验暂不可用');
    expect(screen.getByLabelText('普通消息 HTML 源码')).toBeInTheDocument();
  });
});

describe('TemplateFormattingToolbar and TemplateSyntaxHelp', () => {
  it('filters rich-only actions in standard mode and switches view mode', async () => {
    const user = userEvent.setup();
    const onApplyEdit = vi.fn();
    const onViewModeChange = vi.fn();

    expect(getVisibleToolbarActions('rich').length).toBe(19);
    expect(getVisibleToolbarActions('standard').length).toBeLessThan(19);

    render(
      <>
        <TemplateFormattingToolbar
          previewCodeTab="standard"
          viewMode="split"
          showVarMenu={false}
          varMenuContainer={null}
          groupedVariables={[
            [
              '基础',
              [
                {
                  token: '{{title}}',
                  label: '标题',
                  desc: '媒体标题',
                  sample: '三体',
                  group: '基础',
                },
              ],
            ],
          ]}
          editorRef={createRef<HTMLTextAreaElement>()}
          restoreEditorFocusRef={{ current: false }}
          onApplyEdit={onApplyEdit}
          onShowVarMenuChange={vi.fn()}
          onViewModeChange={onViewModeChange}
        />
        <TemplateSyntaxHelp id="syntax-help-panel" />
      </>
    );

    await user.click(screen.getByRole('button', { name: '加粗 <b>...</b>' }));
    expect(onApplyEdit).toHaveBeenCalledWith(expect.objectContaining({ key: 'b' }));

    await user.click(screen.getByRole('button', { name: '源码' }));
    expect(onViewModeChange).toHaveBeenCalledWith('code');

    expect(document.getElementById('syntax-help-panel')).toHaveTextContent('条件与变量语法');
  });
});
