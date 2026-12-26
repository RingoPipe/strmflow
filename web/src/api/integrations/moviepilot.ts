import type {
  MoviePilotConfig,
  MoviePilotTestResult,
  MpTemplateParseResult,
} from '../../types/config';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export const moviePilotIntegrationsApi = {
  testMoviePilot: (cfg: MoviePilotConfig, opts?: ApiRequestOptions) =>
    req<MoviePilotTestResult>('/api/moviepilot/test', {
      method: 'POST',
      body: JSON.stringify(cfg),
      ...pickRequestOptions(opts),
    }),
  syncMoviePilotTemplates: (cfg: MoviePilotConfig, opts?: ApiRequestOptions) =>
    req<MoviePilotTestResult>('/api/moviepilot/sync-templates', {
      method: 'POST',
      body: JSON.stringify(cfg),
      ...pickRequestOptions(opts),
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
      ...pickRequestOptions(opts),
    }),
};
