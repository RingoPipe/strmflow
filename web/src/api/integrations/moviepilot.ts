import type {
  MoviePilotConfig,
  MoviePilotTestResult,
  MpTemplateParseResult,
} from '../../types/config';
import { type ApiRequestOptions, req } from '../client';

export const moviePilotIntegrationsApi = {
  testMoviePilot: (cfg: MoviePilotConfig, opts?: ApiRequestOptions) =>
    req<MoviePilotTestResult>('/api/moviepilot/test', {
      method: 'POST',
      body: JSON.stringify(cfg),
      signal: opts?.signal,
    }),
  syncMoviePilotTemplates: (cfg: MoviePilotConfig, opts?: ApiRequestOptions) =>
    req<MoviePilotTestResult>('/api/moviepilot/sync-templates', {
      method: 'POST',
      body: JSON.stringify(cfg),
      signal: opts?.signal,
    }),
  testMoviePilotParse: (
    payload: {
      sample: string;
      media_kind?: string;
      movie_rename_format: string;
      tv_rename_format: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<MpTemplateParseResult>('/api/moviepilot/test-parse', {
      method: 'POST',
      body: JSON.stringify(payload),
      signal: opts?.signal,
    }),
};
