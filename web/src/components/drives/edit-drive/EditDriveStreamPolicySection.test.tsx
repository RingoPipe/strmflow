import { render } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import { parseOpenListConfig } from '../../../types/drives';
import type { StreamPolicyFieldProps } from '../../stream-policy/streamPolicyTypes';
import type { EditDriveDraft } from './editDriveForm';
import { EditDriveStreamPolicySection } from './EditDriveStreamPolicySection';

let latestProps: StreamPolicyFieldProps | null = null;

function requireTreePullProps(): Extract<StreamPolicyFieldProps, { mode: 'tree_pull' }> {
  if (!latestProps || latestProps.mode !== 'tree_pull') {
    throw new Error('Expected tree_pull StreamPolicyField props');
  }
  return latestProps;
}

vi.mock('../../stream-policy/StreamPolicyFieldView', () => ({
  StreamPolicyField: (props: StreamPolicyFieldProps) => {
    latestProps = props;
    return <div data-testid="stream-policy-mock" />;
  },
}));

function makeDraft(overrides: Partial<EditDriveDraft> = {}): EditDriveDraft {
  const original = overrides.original ?? makeDrive({ is_team_drive: true, drive_id: 'drv-1' });
  return {
    original,
    provider_type: original.provider_type === 'open_list' ? 'open_list' : 'google_drive',
    openlist_config: parseOpenListConfig(original.provider_config_json),
    account_id: original.account_id,
    watch_account_id: original.watch_account_id || '',
    pool_id: original.pool_id || '',
    pull_concurrency_mode: original.pull_concurrency_mode === 'manual' ? 'manual' : 'auto',
    pull_concurrency: original.pull_concurrency || 0,
    pull_stream_cap: original.pull_stream_cap || 0,
    drive_name: original.drive_name,
    remark: original.remark,
    ...overrides,
  };
}

describe('EditDriveStreamPolicySection', () => {
  const accounts = [makeAccount({ id: 'acc-1' })];
  const pools = [makePool({ id: 'pool-1' })];

  it('returns null for personal drives or root drive', () => {
    latestProps = null;
    const onChange = vi.fn();
    const { container } = render(
      <EditDriveStreamPolicySection
        editDrive={makeDraft({
          original: makeDrive({ is_team_drive: false, drive_id: 'root' }),
        })}
        accounts={accounts}
        pools={pools}
        busy={false}
        onChange={onChange}
        onContinueCalibrate={vi.fn()}
        onRecalibrate={vi.fn()}
      />
    );
    expect(container.firstChild).toBeNull();
    expect(latestProps).toBeNull();
  });

  it('wires mode changes, concurrency, stream cap, and reset lock callbacks', () => {
    latestProps = null;
    const onChange = vi.fn();
    const draft = makeDraft({
      original: makeDrive({
        is_team_drive: true,
        drive_id: 'drv-1',
        pull_concurrency_mode: 'auto',
        pull_concurrency: 6,
        total_nodes: 12000,
      }),
      pull_concurrency_mode: 'auto',
      pull_concurrency: 6,
    });

    const { rerender } = render(
      <EditDriveStreamPolicySection
        editDrive={draft}
        accounts={accounts}
        pools={pools}
        busy={false}
        onChange={onChange}
        onContinueCalibrate={vi.fn()}
        onRecalibrate={vi.fn()}
      />
    );

    const props = requireTreePullProps();

    props.onModeChange('manual', 4);
    expect(onChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ pull_concurrency_mode: 'manual', pull_concurrency: 4 })
    );

    props.onModeChange('auto', 4);
    expect(onChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ pull_concurrency_mode: 'auto', pull_concurrency: 6 })
    );

    props.onConcurrencyChange(10);
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ pull_concurrency: 10 }));

    props.onStreamCapChange(16);
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ pull_stream_cap: 16 }));

    props.onResetLock();
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ pull_concurrency: 0 }));

    // Switching back to auto resets concurrency to 0 when original drive was manual
    const manualOriginalDraft = makeDraft({
      original: makeDrive({
        is_team_drive: true,
        drive_id: 'drv-2',
        pull_concurrency_mode: 'manual',
        pull_concurrency: 8,
      }),
      pull_concurrency_mode: 'manual',
      pull_concurrency: 8,
    });
    rerender(
      <EditDriveStreamPolicySection
        editDrive={manualOriginalDraft}
        accounts={accounts}
        pools={pools}
        busy={false}
        onChange={onChange}
        onContinueCalibrate={vi.fn()}
        onRecalibrate={vi.fn()}
      />
    );
    requireTreePullProps().onModeChange('auto', 4);
    expect(onChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ pull_concurrency_mode: 'auto', pull_concurrency: 0 })
    );

    // Zero total_nodes omits totalNodesLabel and auto original with 0 concurrency stays 0
    const zeroNodesDraft = makeDraft({
      original: makeDrive({
        is_team_drive: true,
        drive_id: 'drv-3',
        pull_concurrency_mode: 'auto',
        pull_concurrency: 0,
        total_nodes: 0,
      }),
      pull_concurrency_mode: 'manual',
      pull_concurrency: 4,
    });
    rerender(
      <EditDriveStreamPolicySection
        editDrive={zeroNodesDraft}
        accounts={accounts}
        pools={pools}
        busy={false}
        onChange={onChange}
        onContinueCalibrate={vi.fn()}
        onRecalibrate={vi.fn()}
      />
    );
    const zeroProps = requireTreePullProps();
    expect(zeroProps.totalNodesLabel).toBeUndefined();
    zeroProps.onModeChange('auto', 4);
    expect(onChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ pull_concurrency_mode: 'auto', pull_concurrency: 0 })
    );
  });
});
