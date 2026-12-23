import type { MoviePilotConfig, MpTemplateParseResult } from '../../types/config';
import { MoviePilotConnectionPanel } from './MoviePilotConnectionPanel';
import { MoviePilotTemplatePanel } from './MoviePilotTemplatePanel';

interface MoviePilotTabProps {
  mpCfg: MoviePilotConfig;
  testingMp: boolean;
  syncingMp: boolean;
  testingParse: boolean;
  parseResult: MpTemplateParseResult | null;
  onChangeMpCfg: (next: MoviePilotConfig) => void;
  onTestConnection: () => void;
  onSyncTemplates: () => void;
  onTestParse: (sample: string, mediaKind: string) => void;
}

export function MoviePilotTab({
  mpCfg,
  testingMp,
  syncingMp,
  testingParse,
  parseResult,
  onChangeMpCfg,
  onTestConnection,
  onSyncTemplates,
  onTestParse,
}: MoviePilotTabProps) {
  return (
    <div className="space-y-5">
      <MoviePilotTemplatePanel
        mpCfg={mpCfg}
        testingParse={testingParse}
        parseResult={parseResult}
        onChangeMpCfg={onChangeMpCfg}
        onTestParse={onTestParse}
      />

      <MoviePilotConnectionPanel
        mpCfg={mpCfg}
        testingMp={testingMp}
        syncingMp={syncingMp}
        onChangeMpCfg={onChangeMpCfg}
        onTestConnection={onTestConnection}
        onSyncTemplates={onSyncTemplates}
      />
    </div>
  );
}
