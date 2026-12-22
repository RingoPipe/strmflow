import { createRef } from 'react';
import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeConfig, makeDrive, makePool, makeTask } from '../test/fixtures';
import { AppHeader } from './shell/AppHeader';
import { ConfirmProvider } from './ui/ConfirmDialog';
import { PageHeader } from './ui/PageHeader';
import { AccountPoolTab } from './AccountPoolTab';
import { DrivesListTable } from './drives/list/DrivesListTable';
import { DuplicatesTable } from './drives/DuplicatesTable';
import { EmbyServersTable } from './emby-plugin/EmbyServersTable';
import { ExecutionBatchesTab } from './logs-center/ExecutionBatchesTab';
import { MediaActivitiesTab } from './logs-center/MediaActivitiesTab';
import { TelegramChannelTab } from './notify-pipelines/TelegramChannelTab';
import { WeChatChannelTab } from './notify-pipelines/WeChatChannelTab';
import { OutboundWebhooksTab } from './notify-pipelines/OutboundWebhooksTab';
import { CustomNotifyTab } from './notify-pipelines/CustomNotifyTab';
import { AlistTargetsTab } from './storage/AlistTargetsTab';
import { MountChecksTab } from './storage/MountChecksTab';
import { RcloneTargetsTab } from './storage/RcloneTargetsTab';
import { TasksListTable } from './tasks/TasksListTable';
import { WorkflowListSidebar } from './workflows/WorkflowListSidebar';

function renderViewShell(title: string, children: React.ReactNode) {
  return render(
    <ConfirmProvider>
      <AppHeader
        activeNavGroup="功能模块"
        activeNavLabel={title}
        mobileNavOpen={false}
        onOpenMobileNav={vi.fn()}
        mobileMenuBtnRef={createRef<HTMLButtonElement>()}
        approvalCount={0}
        onOpenApprovalsModal={vi.fn()}
        driveCount={1}
        taskCount={1}
        dark={false}
        onToggleDark={vi.fn()}
        authEnabled={false}
        onLogout={vi.fn()}
      />
      <main>
        <PageHeader title={title} />
        {children}
      </main>
    </ConfirmProvider>
  );
}

async function expectValidHeadingHierarchy(
  container: HTMLElement,
  expectedH1: string,
  expectedH2: string
) {
  const h1s = screen.getAllByRole('heading', { level: 1 });
  expect(h1s).toHaveLength(1);
  expect(h1s[0]).toHaveTextContent(expectedH1);
  expect(screen.getByRole('heading', { level: 2, name: expectedH2 })).toBeInTheDocument();

  const results = await axe.run(container, {
    runOnly: { type: 'rule', values: ['heading-order'] },
  });
  expect(results.violations).toEqual([]);
}

describe('Heading hierarchy across primary views', () => {
  it('exposes sole h1 and visible h2 on AccountPoolTab', async () => {
    const { container } = renderViewShell(
      '账号授权',
      <AccountPoolTab
        accounts={[makeAccount()]}
        pools={[makePool()]}
        healthList={[]}
        onRefreshAll={vi.fn().mockResolvedValue(undefined)}
        notify={vi.fn()}
      />
    );
    await expectValidHeadingHierarchy(container, '账号授权', '号池分组');
  });

  it('exposes sole h1 and visible h2 on DrivesListTable and DuplicatesTable', async () => {
    const driveActions = {
      onBrowse: vi.fn(),
      onIncrementalSync: vi.fn().mockResolvedValue(undefined),
      onFullTreePull: vi.fn().mockResolvedValue(undefined),
      onToggleWatch: vi.fn().mockResolvedValue(undefined),
      onLoadDuplicates: vi.fn(),
      onEditDrive: vi.fn(),
      onDeleteDrive: vi.fn().mockResolvedValue(undefined),
      onControlJob: vi.fn().mockResolvedValue(undefined),
    };
    const { container: drivesContainer, unmount } = renderViewShell(
      '网盘与目录树',
      <DrivesListTable
        drives={[makeDrive()]}
        accounts={[makeAccount()]}
        pools={[makePool()]}
        driveJobById={new Map()}
        pendingJobs={{}}
        jobsFetchedAt={Date.now()}
        actions={driveActions}
      />
    );
    await expectValidHeadingHierarchy(drivesContainer, '网盘与目录树', '已接入网盘');
    unmount();

    const { container: dupContainer } = renderViewShell(
      '网盘与目录树',
      <DuplicatesTable groups={[]} totalLoaded={0} loading={false} />
    );
    await expectValidHeadingHierarchy(dupContainer, '网盘与目录树', '同目录重名项');
  });

  it('exposes sole h1 and visible h2 on TasksListTable', async () => {
    const { container } = render(
      <ConfirmProvider>
        <AppHeader
          activeNavGroup="STRM 同步"
          activeNavLabel="同步任务"
          mobileNavOpen={false}
          onOpenMobileNav={vi.fn()}
          mobileMenuBtnRef={createRef<HTMLButtonElement>()}
          approvalCount={0}
          onOpenApprovalsModal={vi.fn()}
          driveCount={1}
          taskCount={1}
          dark={false}
          onToggleDark={vi.fn()}
          authEnabled={false}
          onLogout={vi.fn()}
        />
        <main>
          <TasksListTable
            tasks={[makeTask()]}
            filtered={[makeTask()]}
            drives={[makeDrive()]}
            pools={[makePool()]}
            accounts={[makeAccount()]}
            activeJobs={[]}
            debounceSeconds={5}
            kw=""
            statusFilter="all"
            driveFilter="all"
            runningTaskId=""
            runningLabel=""
            onKwChange={vi.fn()}
            onStatusFilterChange={vi.fn()}
            onDriveFilterChange={vi.fn()}
            onCreateNew={vi.fn()}
            onEditTask={vi.fn()}
            onCloneTask={vi.fn()}
            onRunTask={vi.fn()}
            onRefreshAll={vi.fn().mockResolvedValue(undefined)}
            onTriggerJobPoll={vi.fn()}
            notify={vi.fn()}
          />
        </main>
      </ConfirmProvider>
    );
    await expectValidHeadingHierarchy(container, '同步任务', '同步任务清单');
  });

  it('exposes sole h1 and visible h2 on WorkflowListSidebar', async () => {
    const { container } = renderViewShell(
      '工作流编排',
      <WorkflowListSidebar
        workflows={[]}
        activeId=""
        showTemplates={false}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        onToggleTemplates={vi.fn()}
        onSelectWorkflow={vi.fn()}
        onCreateWorkflow={vi.fn()}
      />
    );
    await expectValidHeadingHierarchy(container, '工作流编排', '工作流列表 (0)');
  });

  it('exposes sole h1 and visible h2 on ExecutionBatchesTab and MediaActivitiesTab', async () => {
    const { container: batchesContainer, unmount } = renderViewShell(
      '执行记录',
      <ExecutionBatchesTab
        panelId="panel-batches"
        labelledBy="tab-batches"
        historyCount={0}
        filteredHistory={[]}
        taskNames={[]}
        taskFilter="ALL"
        modeFilter="ALL"
        onlyEffective={false}
        onTaskFilterChange={vi.fn()}
        onModeFilterChange={vi.fn()}
        onOnlyEffectiveChange={vi.fn()}
        onSelectDetail={vi.fn()}
      />
    );
    await expectValidHeadingHierarchy(batchesContainer, '执行记录', '执行批次记录');
    unmount();

    const { container: mediaContainer } = renderViewShell(
      '执行记录',
      <MediaActivitiesTab
        panelId="panel-media"
        labelledBy="tab-media"
        activities={[]}
        mediaKindFilter="ALL"
        mediaSearch=""
        onMediaKindFilterChange={vi.fn()}
        onMediaSearchChange={vi.fn()}
      />
    );
    await expectValidHeadingHierarchy(mediaContainer, '执行记录', '媒体增删动态');
  });

  it('exposes sole h1 and visible h2 on Storage tabs and EmbyServersTable', async () => {
    const { container: rcloneContainer, unmount: unmountRclone } = renderViewShell(
      '挂载与缓存',
      <RcloneTargetsTab
        targets={[]}
        onToggle={vi.fn().mockResolvedValue(undefined)}
        onTest={vi.fn().mockResolvedValue(undefined)}
        onEdit={vi.fn()}
        onDelete={vi.fn().mockResolvedValue(undefined)}
      />
    );
    await expectValidHeadingHierarchy(rcloneContainer, '挂载与缓存', 'Rclone RC 实例');
    unmountRclone();

    const { container: alistContainer, unmount: unmountAlist } = renderViewShell(
      '挂载与缓存',
      <AlistTargetsTab
        targets={[]}
        onToggle={vi.fn().mockResolvedValue(undefined)}
        onTest={vi.fn().mockResolvedValue(undefined)}
        onEdit={vi.fn()}
        onDelete={vi.fn().mockResolvedValue(undefined)}
      />
    );
    await expectValidHeadingHierarchy(alistContainer, '挂载与缓存', 'Alist 缓存实例');
    unmountAlist();

    const { container: mountContainer, unmount: unmountMount } = renderViewShell(
      '挂载与缓存',
      <MountChecksTab
        checks={[]}
        onToggle={vi.fn().mockResolvedValue(undefined)}
        onTest={vi.fn().mockResolvedValue(undefined)}
        onEdit={vi.fn()}
        onDelete={vi.fn().mockResolvedValue(undefined)}
      />
    );
    await expectValidHeadingHierarchy(mountContainer, '挂载与缓存', '掉盘检测规则');
    unmountMount();

    const { container: embyContainer } = renderViewShell(
      '媒体服务器',
      <EmbyServersTable
        servers={[]}
        onToggleEnabled={vi.fn().mockResolvedValue(undefined)}
        onTestServer={vi.fn().mockResolvedValue(undefined)}
        onEditServer={vi.fn()}
        onDeleteServer={vi.fn().mockResolvedValue(undefined)}
      />
    );
    await expectValidHeadingHierarchy(embyContainer, '媒体服务器', 'Emby / Jellyfin 服务器');
  });

  it('nests h3 subheadings cleanly under Panel h2 in notify channel tabs', async () => {
    const cfg = makeConfig();

    const { container: tgContainer, unmount: unmountTg } = renderViewShell(
      '消息与 Webhook',
      <TelegramChannelTab value={cfg.telegram} onChange={vi.fn()} />
    );
    await expectValidHeadingHierarchy(tgContainer, '消息与 Webhook', '消息模板与预览');
    expect(
      screen.getByRole('heading', { level: 3, name: '消息模板与预览工作台' })
    ).toBeInTheDocument();
    unmountTg();

    const { container: wcContainer, unmount: unmountWc } = renderViewShell(
      '消息与 Webhook',
      <WeChatChannelTab value={cfg.wechat} onChange={vi.fn()} />
    );
    await expectValidHeadingHierarchy(wcContainer, '消息与 Webhook', '消息样式与图文预览');
    expect(
      screen.getByRole('heading', { level: 3, name: '企业微信卡片样式与图文配置' })
    ).toBeInTheDocument();
    unmountWc();

    const { container: whContainer, unmount: unmountWh } = renderViewShell(
      '消息与 Webhook',
      <OutboundWebhooksTab
        webhooks={[]}
        onToggleEnabled={vi.fn().mockResolvedValue(undefined)}
        onEdit={vi.fn()}
        onDelete={vi.fn().mockResolvedValue(undefined)}
      />
    );
    await expectValidHeadingHierarchy(whContainer, '消息与 Webhook', '下游 Webhook');
    unmountWh();

    const { container: customContainer } = renderViewShell(
      '消息与 Webhook',
      <CustomNotifyTab value={cfg.custom_notify} onChange={vi.fn()} />
    );
    await expectValidHeadingHierarchy(customContainer, '消息与 Webhook', '自定义 HTTP 通知配置');
  });
});
