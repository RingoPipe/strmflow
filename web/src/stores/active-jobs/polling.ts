import { authApi } from '../../api/auth';
import { isAbortError, isUnauthorizedError } from '../../api/client';
import { applyJobsSnapshot, isStalePollRequestSeq, nextPollRequestSeq } from './state';
import type { PollActiveJobsOptions } from './types';

export async function pollActiveJobs(options: PollActiveJobsOptions): Promise<void> {
  const seq = nextPollRequestSeq();
  try {
    const jobs = await authApi.listActiveJobs({ signal: options.signal });
    if (isStalePollRequestSeq(seq) || options.signal?.aborted) {
      return;
    }
    const completedKinds = applyJobsSnapshot(jobs);
    if (completedKinds.length > 0) {
      options.onCompletedJobs?.(completedKinds);
    }
  } catch (err: unknown) {
    if (isAbortError(err) || isUnauthorizedError(err)) return;
  }
}
