import { useId } from 'react';
import { Code2 } from 'lucide-react';
import { Modal } from '../ui/Modal';
import { StudioModalFooter } from './telegram-studio/StudioModalFooter';
import { StudioWorkspaceBody } from './telegram-studio/StudioWorkspaceBody';
import {
  useTelegramTemplateStudio,
  type UseTelegramTemplateStudioParams,
} from './telegram-studio/useTelegramTemplateStudio';

export function TelegramTemplateStudioModal(props: UseTelegramTemplateStudioParams) {
  const { open, event, telegramConfig, editingTemplate, onSaveAsTemplate, onClose } = props;
  const studio = useTelegramTemplateStudio(props);
  const studioTabsId = useId();
  const syntaxHelpId = useId();

  const handleOpenSaveAsBar = () => {
    if (!studio.templateName.trim()) {
      studio.setTemplateName(`${studio.eventMeta.label} · 自定义模板`);
    }
    studio.setShowSaveAsBar(true);
  };

  return (
    <Modal
      open={open}
      dirty={studio.isDirty}
      busy={studio.transpiling || studio.testingScenario !== ''}
      title="通知模板工作台"
      subtitle={`${studio.eventMeta.label} · ${studio.eventMeta.subtitle}`}
      headerIcon={
        <span className="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-border-subtle bg-surface-subtle text-ink-primary">
          <Code2 className="h-4.5 w-4.5" aria-hidden="true" />
        </span>
      }
      closeLabel="关闭模板工作台"
      widthCls="max-w-[1240px]"
      heightCls="sf-h-viewport sm:sf-h-90vh sm:max-h-[860px]"
      radiusCls="rounded-none sm:rounded-2xl"
      bodyClassName="flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden"
      footerClassName="shrink-0 flex flex-wrap items-center justify-between gap-2 border-t border-border-subtle bg-surface-subtle/40 px-4 py-3 sm:px-5"
      onClose={onClose}
      onEscapeKeyDown={(e) => {
        if (studio.showVarMenu) {
          e.preventDefault();
          studio.setShowVarMenu(false);
          return;
        }
        if (studio.showSyntaxHelp) {
          e.preventDefault();
          studio.setShowSyntaxHelp(false);
        }
      }}
      footer={({ requestClose }) =>
        open ? (
          <StudioModalFooter
            scenarios={studio.scenarios}
            testingScenario={studio.testingScenario}
            busy={studio.transpiling || studio.testingScenario !== ''}
            canSaveAsTemplate={Boolean(onSaveAsTemplate)}
            showSaveAsBar={studio.showSaveAsBar}
            applyDisabled={studio.validating || studio.totalErrors > 0}
            onSendTest={(scenarioKey) => void studio.handleSendTest(scenarioKey)}
            onOpenSaveAsBar={handleOpenSaveAsBar}
            onResetCurrent={studio.handleResetCurrent}
            onRequestClose={requestClose}
            onSave={studio.handleSave}
          />
        ) : undefined
      }
    >
      {open ? (
        <StudioWorkspaceBody
          event={event}
          telegramConfig={telegramConfig}
          canSaveAsTemplate={Boolean(onSaveAsTemplate)}
          isEditingTemplate={Boolean(editingTemplate)}
          studioTabsId={studioTabsId}
          syntaxHelpId={syntaxHelpId}
          studio={studio}
        />
      ) : null}
    </Modal>
  );
}
