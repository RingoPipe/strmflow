import { useState } from 'react';
import type { SaProvisionFieldKey, SaProvisionSourceMode } from '../saProvisionHelpers';

interface UseSaProvisionSourceStateParams {
  clearField: (field: SaProvisionFieldKey) => void;
  clearAll: () => void;
}

export function useSaProvisionSourceState({
  clearField,
  clearAll,
}: UseSaProvisionSourceStateParams) {
  const [sourceMode, setSourceModeState] = useState<SaProvisionSourceMode>('generate');
  const [createNewProject, setCreateNewProjectState] = useState(false);
  const [projectId, setProjectIdState] = useState('');
  const [newProjectName, setNewProjectName] = useState('StrmFlow SA Pool');
  const [saCount, setSaCountState] = useState(20);
  const [saPrefix, setSaPrefix] = useState('sf-sa');
  const [readOnlyLock, setReadOnlyLock] = useState(true);
  const [targetPoolId, setTargetPoolId] = useState('');
  const [newPoolName, setNewPoolName] = useState('');

  const setSourceMode = (next: SaProvisionSourceMode) => {
    setSourceModeState(next);
    clearAll();
  };

  const setCreateNewProject = (next: boolean) => {
    setCreateNewProjectState(next);
    if (next) clearField('projectId');
  };

  const setProjectId = (next: string) => {
    setProjectIdState(next);
    clearField('projectId');
  };

  const setSaCount = (next: number) => {
    setSaCountState(next);
    clearField('saCount');
  };

  return {
    sourceMode,
    setSourceMode,
    createNewProject,
    setCreateNewProject,
    projectId,
    setProjectId,
    setProjectIdState,
    newProjectName,
    setNewProjectName,
    saCount,
    setSaCount,
    saPrefix,
    setSaPrefix,
    readOnlyLock,
    setReadOnlyLock,
    targetPoolId,
    setTargetPoolId,
    newPoolName,
    setNewPoolName,
  };
}
