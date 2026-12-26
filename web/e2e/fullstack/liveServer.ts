import { spawn, type ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import net, { type AddressInfo, type Socket } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { startUpstreamStubServer, type UpstreamStubServer } from './stubServer';

const MAX_LOG_BUFFER_CHARS = 65_536;

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const WEB_DIR = path.resolve(__dirname, '..', '..');
const REPO_ROOT = path.resolve(WEB_DIR, '..');
const DIST_DIR = path.join(WEB_DIR, 'dist');

const MIME_TYPES: Record<string, string> = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.webp': 'image/webp',
  '.ico': 'image/x-icon',
  '.woff2': 'font/woff2',
  '.woff': 'font/woff',
  '.txt': 'text/plain; charset=utf-8',
};

export interface LiveFullstackEnv {
  baseUrl: string;
  backendUrl: string;
  adminPassword: string;
  dataDir: string;
  strmDir: string;
  mountDir: string;
  stub: UpstreamStubServer;
  close(): Promise<void>;
}

function resolveStrmflowBinary(): string {
  const fromEnv = process.env.STRMFLOW_BIN?.trim();
  if (fromEnv) {
    const resolved = path.isAbsolute(fromEnv) ? fromEnv : path.resolve(WEB_DIR, fromEnv);
    if (!fs.existsSync(resolved)) {
      throw new Error(`STRMFLOW_BIN points to missing binary: ${resolved}`);
    }
    return resolved;
  }
  const exeName = process.platform === 'win32' ? 'strmflow.exe' : 'strmflow';
  const defaultBin = path.join(REPO_ROOT, 'target', 'debug', exeName);
  if (!fs.existsSync(defaultBin)) {
    throw new Error(
      `Compiled debug binary not found at ${defaultBin}. Run "cargo build --locked" first or set STRMFLOW_BIN.`
    );
  }
  return defaultBin;
}

async function allocateFreePort(): Promise<number> {
  return new Promise<number>((resolve, reject) => {
    const srv = net.createServer();
    srv.once('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address() as AddressInfo;
      srv.close((err) => {
        if (err) reject(err);
        else resolve(addr.port);
      });
    });
  });
}

async function waitForReady(
  backendUrl: string,
  child: ChildProcess,
  getLogs: () => string,
  timeoutMs = 20_000
): Promise<void> {
  const state: { spawnError: Error | null } = { spawnError: null };
  const onError = (err: Error) => {
    state.spawnError = err;
  };
  child.once('error', onError);

  const deadline = Date.now() + timeoutMs;
  try {
    while (Date.now() < deadline) {
      if (state.spawnError) {
        throw new Error(
          `Failed to spawn strmflow: ${state.spawnError.message}.\nLogs:\n${getLogs()}`
        );
      }
      if (child.exitCode !== null || child.signalCode !== null) {
        throw new Error(
          `strmflow exited prematurely (code=${child.exitCode}, signal=${child.signalCode}).\nLogs:\n${getLogs()}`
        );
      }
      try {
        const resp = await fetch(`${backendUrl}/readyz`, {
          signal: AbortSignal.timeout(2_000),
        });
        if (resp.ok) {
          return;
        }
      } catch {
        // Backend is still starting up.
      }
      await new Promise((r) => setTimeout(r, 100));
    }
    throw new Error(
      `Timed out waiting for strmflow /readyz at ${backendUrl}.\nLogs:\n${getLogs()}`
    );
  } finally {
    child.off('error', onError);
  }
}

function shouldProxyPath(pathname: string): boolean {
  return (
    pathname === '/api' ||
    pathname.startsWith('/api/') ||
    pathname === '/gd-webhook' ||
    pathname.startsWith('/gd-webhook/') ||
    pathname === '/healthz' ||
    pathname === '/readyz'
  );
}

async function startStaticProxyServer(backendPort: number): Promise<{
  baseUrl: string;
  close(): Promise<void>;
}> {
  const indexHtmlPath = path.join(DIST_DIR, 'index.html');
  if (!fs.existsSync(indexHtmlPath)) {
    throw new Error(`Built frontend not found at ${indexHtmlPath}. Run "pnpm run build" in web/.`);
  }

  const activeSockets = new Set<Socket>();
  const server = http.createServer((req, res) => {
    const reqUrl = req.url || '/';
    const parsed = new URL(reqUrl, 'http://127.0.0.1');

    if (shouldProxyPath(parsed.pathname)) {
      const proxyReq = http.request(
        {
          hostname: '127.0.0.1',
          port: backendPort,
          path: reqUrl,
          method: req.method,
          headers: req.headers,
        },
        (proxyRes) => {
          res.writeHead(proxyRes.statusCode || 502, proxyRes.headers);
          proxyRes.pipe(res);
        }
      );
      proxyReq.on('error', (err) => {
        if (!res.headersSent) {
          res.writeHead(502, { 'content-type': 'application/json' });
        }
        if (!res.writableEnded) {
          res.end(JSON.stringify({ error: `Proxy error: ${err.message}` }));
        }
      });
      req.once('aborted', () => proxyReq.destroy());
      res.once('close', () => {
        if (!res.writableEnded) {
          proxyReq.destroy();
        }
      });
      req.pipe(proxyReq);
      return;
    }

    let decodedPath: string;
    try {
      decodedPath = decodeURIComponent(parsed.pathname);
    } catch {
      res.writeHead(400, { 'content-type': 'text/plain; charset=utf-8' });
      res.end('Bad Request');
      return;
    }

    const normalizedRel = path.normalize(decodedPath).replace(/^(\.\.(\/|\\|$))+/, '');
    let candidate = path.resolve(DIST_DIR, normalizedRel.replace(/^[/\\]+/, ''));
    const insideDist = candidate === DIST_DIR || candidate.startsWith(`${DIST_DIR}${path.sep}`);
    if (!insideDist || !fs.existsSync(candidate) || fs.statSync(candidate).isDirectory()) {
      candidate = indexHtmlPath;
    }
    const ext = path.extname(candidate).toLowerCase();
    const contentType = MIME_TYPES[ext] || 'application/octet-stream';
    res.writeHead(200, { 'content-type': contentType });
    const readStream = fs.createReadStream(candidate);
    readStream.on('error', () => {
      if (!res.headersSent) {
        res.writeHead(500, { 'content-type': 'text/plain; charset=utf-8' });
      }
      if (!res.writableEnded) {
        res.end('Internal Server Error');
      }
    });
    readStream.pipe(res);
  });

  server.on('connection', (socket: Socket) => {
    activeSockets.add(socket);
    socket.once('close', () => {
      activeSockets.delete(socket);
    });
  });

  await new Promise<void>((resolve, reject) => {
    const onError = (err: Error) => {
      reject(err);
    };
    server.once('error', onError);
    server.listen(0, '127.0.0.1', () => {
      server.off('error', onError);
      resolve();
    });
  });

  const addr = server.address() as AddressInfo;
  let closePromise: Promise<void> | null = null;
  return {
    baseUrl: `http://127.0.0.1:${addr.port}`,
    close: () => {
      if (closePromise) {
        return closePromise;
      }
      closePromise = new Promise<void>((resolve) => {
        let settled = false;
        const finish = () => {
          if (!settled) {
            settled = true;
            clearTimeout(fallbackTimer);
            resolve();
          }
        };
        const fallbackTimer = setTimeout(finish, 3_000);
        fallbackTimer.unref?.();

        server.close(() => finish());
        server.closeAllConnections?.();
        for (const socket of activeSockets) {
          socket.destroy();
        }
        activeSockets.clear();
      });
      return closePromise;
    },
  };
}

async function stopChildProcess(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) {
    child.stdout?.destroy();
    child.stderr?.destroy();
    return;
  }
  await new Promise<void>((resolve) => {
    let settled = false;
    const finish = () => {
      if (!settled) {
        settled = true;
        clearTimeout(killTimer);
        child.off('exit', finish);
        child.off('error', finish);
        child.stdout?.destroy();
        child.stderr?.destroy();
        resolve();
      }
    };
    child.once('exit', finish);
    child.once('error', finish);
    const killTimer = setTimeout(() => {
      try {
        child.kill('SIGKILL');
      } catch {
        // Process already exited.
      }
      finish();
    }, 5_000);
    killTimer.unref?.();
    try {
      child.kill('SIGTERM');
    } catch {
      finish();
    }
  });
}

export async function startLiveFullstackEnv(): Promise<LiveFullstackEnv> {
  const binaryPath = resolveStrmflowBinary();

  let stub: UpstreamStubServer | null = null;
  let tempRoot: string | null = null;
  let child: ChildProcess | null = null;
  let proxyServer: { baseUrl: string; close(): Promise<void> } | null = null;
  let cleanupPromise: Promise<void> | null = null;

  const cleanup = () => {
    if (cleanupPromise) {
      return cleanupPromise;
    }
    cleanupPromise = (async () => {
      const steps: Array<Promise<unknown>> = [];
      if (proxyServer) {
        steps.push(proxyServer.close());
      }
      if (child) {
        steps.push(stopChildProcess(child));
      }
      if (stub) {
        steps.push(stub.close());
      }
      await Promise.allSettled(steps);
      if (tempRoot) {
        try {
          fs.rmSync(tempRoot, { recursive: true, force: true });
        } catch {
          // Best-effort temp directory cleanup.
        }
      }
    })();
    return cleanupPromise;
  };

  try {
    stub = await startUpstreamStubServer();
    tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'strmflow-e2e-'));
    const dataDir = path.join(tempRoot, 'data');
    const strmDir = path.join(tempRoot, 'strm');
    const mountDir = path.join(tempRoot, 'mount');
    fs.mkdirSync(dataDir, { recursive: true });
    fs.mkdirSync(strmDir, { recursive: true });
    fs.mkdirSync(mountDir, { recursive: true });

    const adminPassword = 'e2e-admin-password-2026';
    const backendPort = await allocateFreePort();
    const backendUrl = `http://127.0.0.1:${backendPort}`;

    let logBuffer = '';
    const appendLogs = (chunk: Buffer) => {
      logBuffer += chunk.toString('utf8');
      if (logBuffer.length > MAX_LOG_BUFFER_CHARS) {
        logBuffer = logBuffer.slice(-MAX_LOG_BUFFER_CHARS);
      }
    };

    child = spawn(
      binaryPath,
      [
        '--listen',
        `127.0.0.1:${backendPort}`,
        '--data-dir',
        dataDir,
        '--allowed-local-roots',
        `${strmDir},${mountDir}`,
        '--test-gdrive-api-base',
        stub.baseUrl,
        '--test-gdrive-oauth-base',
        stub.baseUrl,
        '--test-github-api-base',
        stub.baseUrl,
      ],
      {
        cwd: tempRoot,
        env: {
          ...process.env,
          STRMFLOW_DATA_DIR: dataDir,
          STRMFLOW_ADMIN_PASSWORD: adminPassword,
          STRMFLOW_LOG_LEVEL: 'info',
        },
        stdio: ['ignore', 'pipe', 'pipe'],
      }
    );

    child.stdout?.on('data', appendLogs);
    child.stderr?.on('data', appendLogs);

    await waitForReady(backendUrl, child, () => logBuffer);
    proxyServer = await startStaticProxyServer(backendPort);

    return {
      baseUrl: proxyServer.baseUrl,
      backendUrl,
      adminPassword,
      dataDir,
      strmDir,
      mountDir,
      stub,
      close: cleanup,
    };
  } catch (err) {
    await cleanup();
    throw err;
  }
}
