import { useEffect, useRef, useState } from 'react';
import { integrationsApi } from '../../../../api/integrations';
import { notify } from '../../../../stores/toastStore';
import { extractApiMessage, normalizeSecretForSubmit } from '../../validationHelpers';
import { buildTestTelegramConfig } from '../studioDraftHelpers';
import type { UseTelegramStudioActionsParams } from './types';

type RemoteActionParams = Pick<
  UseTelegramStudioActionsParams,
  | 'open'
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
    open = true,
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
  const mountedRef = useRef(true);
  const transpilingRef = useRef(false);
  const testingRef = useRef(false);
  const sessionSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      sessionSeqRef.current += 1;
    };
  }, []);

  useEffect(() => {
    sessionSeqRef.current += 1;
    transpilingRef.current = false;
    testingRef.current = false;
    setTranspiling(false);
    setTestingScenario('');
  }, [open, event]);

  const handleTranspile = async () => {
    if (!open || transpilingRef.current) return;
    const seq = sessionSeqRef.current;
    transpilingRef.current = true;
    setTranspiling(true);
    try {
      const res = await integrationsApi.transpileTelegramTemplate({
        event,
        standard_template: stdDraft,
      });
      if (!mountedRef.current || sessionSeqRef.current !== seq) return;
      if (!res || typeof res !== 'object' || typeof res.rich_html !== 'string') {
        notify('error', '转译接口返回格式异常');
        return;
      }
      setRichDraft(res.rich_html);
      setActiveTab('rich');
      setLastCodeTab('rich');
      notify('success', '已按普通模板重新转译为 Rich Message HTML');
    } catch (e) {
      if (!mountedRef.current || sessionSeqRef.current !== seq) return;
      notify('error', e instanceof Error ? e.message : '转译失败');
    } finally {
      if (sessionSeqRef.current === seq) {
        transpilingRef.current = false;
        if (mountedRef.current) {
          setTranspiling(false);
        }
      }
    }
  };

  const handleSendTest = async (scenario: string) => {
    if (!open || testingRef.current) return;
    const seq = sessionSeqRef.current;
    testingRef.current = true;
    setTestingScenario(scenario);
    try {
      const sanitizedTelegram = {
        ...telegramConfig,
        bot_token: normalizeSecretForSubmit(telegramConfig.bot_token),
        tmdb_api_key: normalizeSecretForSubmit(
          telegramConfig.tmdb_api_key,
          telegramConfig.clear_tmdb_api_key
        ),
      };
      const res = await integrationsApi.testTelegramTemplate({
        event,
        scenario,
        mode: previewCodeTab === 'rich' ? 'rich' : 'standard',
        telegram: buildTestTelegramConfig({
          event,
          telegramConfig: sanitizedTelegram,
          stdDraft,
          richDraft,
          buttonsDraft,
          posterStyleDraft,
          defaultStd,
          defaultRich,
          defaultButtons,
        }),
      });
      if (!mountedRef.current || sessionSeqRef.current !== seq) return;
      notify('success', extractApiMessage(res, '测试消息已发送'));
    } catch (e) {
      if (!mountedRef.current || sessionSeqRef.current !== seq) return;
      notify('error', e instanceof Error ? e.message : '发送测试消息失败');
    } finally {
      if (sessionSeqRef.current === seq) {
        testingRef.current = false;
        if (mountedRef.current) {
          setTestingScenario('');
        }
      }
    }
  };

  return {
    transpiling,
    testingScenario,
    handleTranspile,
    handleSendTest,
  };
}
