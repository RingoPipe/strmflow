import { useEffect, useState } from 'react';
import { DedupeWritePolicySection } from './DedupeWritePolicySection';
import { MetaDownloadPolicySection } from './MetaDownloadPolicySection';
import { MetaUploadPolicySection } from './MetaUploadPolicySection';
import { TreePullPolicySection } from './TreePullPolicySection';
import { hasActiveStreamCapOverride } from './streamPolicyHelpers';
import type { StreamPolicyFieldProps } from './streamPolicyTypes';

export function StreamPolicyField(props: StreamPolicyFieldProps) {
  const hasActiveCapOverride = hasActiveStreamCapOverride(props);
  const [capOpen, setCapOpen] = useState(hasActiveCapOverride);

  useEffect(() => {
    if (hasActiveCapOverride) {
      setCapOpen(true);
    }
  }, [hasActiveCapOverride]);

  const toggleCap = () => setCapOpen((v) => !v);

  if (props.mode === 'tree_pull') {
    return <TreePullPolicySection {...props} capOpen={capOpen} onToggleCap={toggleCap} />;
  }

  if (props.mode === 'meta_stream' && props.direction === 'download') {
    return <MetaDownloadPolicySection {...props} capOpen={capOpen} onToggleCap={toggleCap} />;
  }

  if (props.mode === 'meta_stream' && props.direction === 'upload') {
    return <MetaUploadPolicySection {...props} capOpen={capOpen} onToggleCap={toggleCap} />;
  }

  return <DedupeWritePolicySection {...props} capOpen={capOpen} onToggleCap={toggleCap} />;
}
