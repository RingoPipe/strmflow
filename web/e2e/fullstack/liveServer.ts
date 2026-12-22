import { spawn, type ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import net, { type AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { startUpstreamStubServer, type UpstreamStubServer } from './stubServer';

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
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) {
      throw new Error(
        `strmflow exited prematurely with code ${child.exitCode}.\nLogs:\n${getLogs()}`
      );
    }
    try {
      const resp = await fetch(`${backendUrl}/readyz`);
      if (resp.ok) {
        return;
      }
    } catch {
      // Backend is still starting up.
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`Timed out waiting for strmflow /readyz at ${backendUrl}.\nLogs:\n${getLogs()}`);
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
        res.end(JSON.stringify({ error: `Proxy error: ${err.message}` }));
      });
      req.pipe(proxyReq);
      return;
    }

    const decodedPath = decodeURIComponent(parsed.pathname);
    const normalizedRel = path.normalize(decodedPath).replace(/^(\.\.(\/|\\|$))+/, '');
    let candidate = path.join(DIST_DIR, normalizedRel);
    if (
      !candidate.startsWith(DIST_DIR) ||
      !fs.existsSync(candidate) ||
      fs.statSync(candidate).isDirectory()
    ) {
      candidate = indexHtmlPath;
    }
    const ext = path.extname(candidate).toLowerCase();
    const contentType = MIME_TYPES[ext] || 'application/octet-stream';
    res.writeHead(200, { 'content-type': contentType });
    fs.createReadStream(candidate).pipe(res);
  });

  await new Promise<void>((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve());
  });

  const addr = server.address() as AddressInfo;
  return {
    baseUrl: `http://127.0.0.1:${addr.port}`,
    close: () =>
      new Promise<void>((resolve) => {
        server.closeAllConnections?.();
        server.close(() => resolve());
      }),
  };
}

async function stopChildProcess(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.killed) {
    return;
  }
  await new Promise<void>((resolve) => {
    let settled = false;
    const finish = () => {
      if (!settled) {
        settled = true;
        clearTimeout(killTimer);
        resolve();
      }
    };
    child.once('exit', finish);
    const killTimer = setTimeout(() => {
      try {
        child.kill('SIGKILL');
      } catch {
        // Process already exited.
      }
      finish();
    }, 5_000);
    try {
      child.kill('SIGTERM');
    } catch {
      finish();
    }
  });
}

export async function startLiveFullstackEnv(): Promise<LiveFullstackEnv> {
  const binaryPath = resolveStrmflowBinary();
  const stub = await startUpstreamStubServer();
  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'strmflow-e2e-'));
  const dataDir = path.join(tempRoot, 'data');
  const strmDir = path.join(tempRoot, 'strm');
  const mountDir = path.join(tempRoot, 'mount');
  fs.mkdirSync(dataDir, { recursive: true });
  fs.mkdirSync(strmDir, { recursive: true });
  fs.mkdirSync(mountDir, { recursive: true });

  const adminPassword = 'e2e-admin-password-2026';
  const backendPort = await allocateFreePort();
  const backendUrl = `http://127.0.0.1:${backendPort}`;

  const logChunks: string[] = [];
  const child = spawn(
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

  child.stdout?.on('data', (chunk: Buffer) => logChunks.push(chunk.toString('utf8')));
  child.stderr?.on('data', (chunk: Buffer) => logChunks.push(chunk.toString('utf8')));

  let proxyServer: { baseUrl: string; close(): Promise<void> } | null = null;
  try {
    await waitForReady(backendUrl, child, () => logChunks.join(''));
    proxyServer = await startStaticProxyServer(backendPort);
  } catch (err) {
    await stopChildProcess(child);
    if (proxyServer) {
      await proxyServer.close();
    }
    await stub.close();
    fs.rmSync(tempRoot, { recursive: true, force: true });
    throw err;
  }

  return {
    baseUrl: proxyServer.baseUrl,
    backendUrl,
    adminPassword,
    dataDir,
    strmDir,
    mountDir,
    stub,
    async close() {
      await proxyServer.close();
      await stopChildProcess(child);
      await stub.close();
      fs.rmSync(tempRoot, { recursive: true, force: true });
    },
  };
}
