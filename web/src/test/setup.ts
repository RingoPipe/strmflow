import '@testing-library/jest-dom/vitest';
import { cleanup } from '@testing-library/react';
import { afterEach, beforeEach, vi } from 'vitest';
import { clearSseLogs, syncSseConnection } from '../stores/sseLogStore';
import { resetActiveJobsStore } from '../stores/activeJobsStore';
import { registerJobPollTrigger, resetAppDomainsStore } from '../stores/appDomainsStore';
import { resetOverviewStore } from '../stores/overviewStore';
import { resetToastStore } from '../stores/toastStore';
import { resetServerBuildTrackerForTest } from '../api/client';

export class MemoryStorage implements Storage {
  private store = new Map<string, string>();

  get length(): number {
    return this.store.size;
  }

  clear(): void {
    this.store.clear();
  }

  getItem(key: string): string | null {
    const normalized = String(key);
    return this.store.has(normalized) ? this.store.get(normalized)! : null;
  }

  key(index: number): string | null {
    return Array.from(this.store.keys())[index] ?? null;
  }

  removeItem(key: string): void {
    this.store.delete(String(key));
  }

  setItem(key: string, value: string): void {
    this.store.set(String(key), String(value));
  }
}

export class MockEventSource {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSED = 2;
  static instances: MockEventSource[] = [];

  readonly CONNECTING = 0;
  readonly OPEN = 1;
  readonly CLOSED = 2;

  url: string;
  withCredentials = false;
  readyState: number = MockEventSource.CONNECTING;
  onopen: ((ev: Event) => unknown) | null = null;
  onmessage: ((ev: MessageEvent) => unknown) | null = null;
  onerror: ((ev: Event) => unknown) | null = null;
  closed = false;
  private listeners = new Map<string, Set<EventListenerOrEventListenerObject>>();

  constructor(url: string | URL) {
    this.url = String(url);
    MockEventSource.instances.push(this);
  }

  emitOpen() {
    this.readyState = MockEventSource.OPEN;
    const event = new Event('open');
    this.onopen?.(event);
    this.dispatchEvent(event);
  }

  emitMessage(data: unknown) {
    const payload = typeof data === 'string' ? data : JSON.stringify(data);
    const event = new MessageEvent('message', { data: payload });
    this.onmessage?.(event);
    this.dispatchEvent(event);
  }

  emitError() {
    const event = new Event('error');
    this.onerror?.(event);
    this.dispatchEvent(event);
  }

  close() {
    this.readyState = MockEventSource.CLOSED;
    this.closed = true;
  }

  addEventListener(type: string, listener: EventListenerOrEventListenerObject | null) {
    if (!listener) return;
    let bucket = this.listeners.get(type);
    if (!bucket) {
      bucket = new Set();
      this.listeners.set(type, bucket);
    }
    bucket.add(listener);
  }

  removeEventListener(type: string, listener: EventListenerOrEventListenerObject | null) {
    if (!listener) return;
    this.listeners.get(type)?.delete(listener);
  }

  dispatchEvent(event: Event): boolean {
    const bucket = this.listeners.get(event.type);
    if (bucket) {
      for (const listener of Array.from(bucket)) {
        if (typeof listener === 'function') {
          listener.call(this, event);
        } else {
          listener.handleEvent(event);
        }
      }
    }
    return !event.defaultPrevented;
  }
}

interface TestHarnessState {
  memoryLocalStorage: MemoryStorage;
  memorySessionStorage: MemoryStorage;
  matchMediaMock: ReturnType<typeof vi.fn<typeof window.matchMedia>>;
  confirmMock: ReturnType<typeof vi.fn<(...args: [message?: string]) => boolean>>;
  openMock: ReturnType<typeof vi.fn<typeof window.open>>;
  fetchMock: ReturnType<typeof vi.fn<typeof fetch>>;
  clipboardWriteTextMock: ReturnType<typeof vi.fn<(text: string) => Promise<void>>>;
  hooksRegistered: boolean;
}

const TEST_HARNESS_SYMBOL = Symbol.for('strmflow.web.testHarness');
const globalHarnessHolder = globalThis as Record<PropertyKey, unknown>;

function createDefaultMatchMedia(query: string): MediaQueryList {
  return {
    matches: false,
    media: query,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(() => false),
  };
}

function getOrCreateHarness(): TestHarnessState {
  const existing = globalHarnessHolder[TEST_HARNESS_SYMBOL] as TestHarnessState | undefined;
  if (existing) return existing;
  const created: TestHarnessState = {
    memoryLocalStorage: new MemoryStorage(),
    memorySessionStorage: new MemoryStorage(),
    matchMediaMock: vi.fn<typeof window.matchMedia>(createDefaultMatchMedia),
    confirmMock: vi.fn<(...args: [message?: string]) => boolean>(() => true),
    openMock: vi.fn<typeof window.open>(() => null),
    fetchMock: vi.fn<typeof fetch>(),
    clipboardWriteTextMock: vi.fn<(text: string) => Promise<void>>(() => Promise.resolve()),
    hooksRegistered: false,
  };
  globalHarnessHolder[TEST_HARNESS_SYMBOL] = created;
  return created;
}

const harness = getOrCreateHarness();
const memoryLocalStorage = harness.memoryLocalStorage;
const memorySessionStorage = harness.memorySessionStorage;

export const matchMediaMock = harness.matchMediaMock;
export const confirmMock = harness.confirmMock;
export const openMock = harness.openMock;
export const fetchMock = harness.fetchMock;
export const clipboardWriteTextMock = harness.clipboardWriteTextMock;

function installGlobalMocks() {
  Object.defineProperty(globalThis, 'localStorage', {
    value: memoryLocalStorage,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(window, 'localStorage', {
    value: memoryLocalStorage,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(globalThis, 'sessionStorage', {
    value: memorySessionStorage,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(window, 'sessionStorage', {
    value: memorySessionStorage,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(globalThis, 'EventSource', {
    value: MockEventSource,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(window, 'EventSource', {
    value: MockEventSource,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(window, 'matchMedia', {
    value: matchMediaMock,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(window, 'confirm', {
    value: confirmMock,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(globalThis, 'confirm', {
    value: confirmMock,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(window, 'open', {
    value: openMock,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(globalThis, 'fetch', {
    value: fetchMock,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(window, 'fetch', {
    value: fetchMock,
    configurable: true,
    writable: true,
  });

  Object.defineProperty(navigator, 'clipboard', {
    value: { writeText: clipboardWriteTextMock },
    configurable: true,
    writable: true,
  });
}

if (!globalThis.ResizeObserver) {
  globalThis.ResizeObserver = class ResizeObserver {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

installGlobalMocks();

function resetMocksAndGlobals() {
  installGlobalMocks();
  matchMediaMock.mockReset().mockImplementation(createDefaultMatchMedia);
  confirmMock.mockReset().mockReturnValue(true);
  openMock.mockReset().mockReturnValue(null);
  clipboardWriteTextMock.mockReset().mockResolvedValue(undefined);
  fetchMock.mockReset().mockImplementation(async (input) => {
    const url =
      typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
    throw new Error(`Unexpected unmocked fetch call to ${url}`);
  });
}

function closeAndClearEventSources() {
  for (const instance of MockEventSource.instances) {
    if (!instance.closed) {
      instance.close();
    }
  }
  MockEventSource.instances = [];
}

function resetDomState() {
  document.documentElement.className = '';
  document.documentElement.removeAttribute('data-theme');
  document.documentElement.removeAttribute('style');
  document.body.className = '';
  document.body.removeAttribute('style');
  document.body.removeAttribute('data-scroll-locked');
  document.body.replaceChildren();
}

if (!harness.hooksRegistered) {
  harness.hooksRegistered = true;

  beforeEach(() => {
    memoryLocalStorage.clear();
    memorySessionStorage.clear();
    resetServerBuildTrackerForTest();
    closeAndClearEventSources();
    resetMocksAndGlobals();
    syncSseConnection(false);
    clearSseLogs();
    resetToastStore();
    resetOverviewStore();
    resetActiveJobsStore();
    resetAppDomainsStore();
    registerJobPollTrigger(null);
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    syncSseConnection(false);
    clearSseLogs();
    resetToastStore();
    resetOverviewStore();
    resetActiveJobsStore();
    resetAppDomainsStore();
    registerJobPollTrigger(null);
    resetServerBuildTrackerForTest();
    closeAndClearEventSources();
    memoryLocalStorage.clear();
    memorySessionStorage.clear();
    resetDomState();
    resetMocksAndGlobals();
  });
}
