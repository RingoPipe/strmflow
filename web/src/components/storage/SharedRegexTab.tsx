import type { RegexMappingRule } from '../../types/common';
import { Panel } from '../ui/Layout';
import { RegexRulesEditor } from '../editors/RuleEditors';

interface SharedRegexTabProps {
  rules: RegexMappingRule[];
  onChange: (next: RegexMappingRule[]) => void;
}

export function SharedRegexTab({ rules, onChange }: SharedRegexTabProps) {
  return (
    <Panel title="全局 Rclone 正则路径映射">
      <RegexRulesEditor rules={rules} onChange={onChange} showTester={true} />
    </Panel>
  );
}
