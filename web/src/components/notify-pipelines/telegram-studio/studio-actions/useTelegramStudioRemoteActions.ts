import { useState } from 'react';
import { integrationsApi } from '../../../../api/integrations';
import { notify } from '../../../../stores/toastStore';
import { buildTestTelegramConfig } from '../studioDraftHelpers';
import type { UseTelegramStudioActionsParams } from './types';

type RemoteActionParams = Pick<
  UseTelegramStudioActionsParams,
  | 'event'
  | 'telegramConfig'
  | 'previewCodeTab'
  | 'stdDraft'
  | 'richDraft'
  | 'buttonsDraft'
  | 'posterStyleDraft'
  | 'defaultStd'
  | 'defaultRich'
  | 'defaultButtons'
  | 'setActiveTab'
  | 'setLastCodeTab'
  | 'setRichDraft'
>;

export function useTelegramStudioRemoteActions(params: RemoteActionParams) {
  const {
    event,
    telegramConfig,
    previewCodeTab,
    stdDraft,
    richDraft,
    buttonsDraft,
    posterStyleDraft,
    defaultStd,
    defaultRich,
    defaultButtons,
    setActiveTab,
    setLastCodeTab,
    setRichDraft,
  } = params;

  const [transpiling, setTranspiling] = useState(false);
  const [testingScenario, setTestingScenario] = useState('');

  const handleTranspile = async () => {
    setTranspiling(true);
    try {
      const res = await integrationsApi.transpileTelegramTemplate({
        event,
        standard_template: stdDraft,
      });
      setRichDraft(res.rich_html);
      setActiveTab('rich');
      setLastCodeTab('rich');
      notify('success', '已按普通模板重新转译为 Rich Message HTML');
    } catch (e) {
      notify('error', e instanceof Error ? e.message : '转译失败');
    } finally {
      setTranspiling(false);
    }
  };

  const handleSendTest = async (scenario: string) => {
    setTestingScenario(scenario);
    try {
      const res = await integrationsApi.testTelegramTemplate({
        event,
        scenario,
        mode: previewCodeTab === 'rich' ? 'rich' : 'standard',
        telegram: buildTestTelegramConfig({
          event,
          telegramConfig,
          stdDraft,
          richDraft,
          buttonsDraft,
          posterStyleDraft,
          defaultStd,
          defaultRich,
          defaultButtons,
        }),
      });
      notify('success', res.message);
    } catch (e) {
      notify('error', e instanceof Error ? e.message : '发送测试消息失败');
    } finally {
      setTestingScenario('');
    }
  };

  return {
    transpiling,
    testingScenario,
    handleTranspile,
    handleSendTest,
  };
}
