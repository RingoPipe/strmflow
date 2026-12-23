import type { SaProjectRiskLevel } from './types';

export const SA_COUNT_PRESETS = [10, 15, 20, 25, 30] as const;

export function clampSaCount(value: number | string): number {
  const numeric = Number(value) || 1;
  return Math.max(1, Math.min(100, numeric));
}

export function estimateProvisionSeconds(saCount: number): number {
  return Math.ceil(saCount * 1.6);
}

export function getProjectedProjectSaCount(
  createNewProject: boolean,
  existingSaInProject: number,
  saCount: number
): number {
  return createNewProject ? saCount : existingSaInProject + saCount;
}

export function getProjectSaRiskLevel(projectedProjectSas: number): SaProjectRiskLevel {
  if (projectedProjectSas > 50) return 'high';
  if (projectedProjectSas > 30) return 'medium';
  return 'safe';
}
