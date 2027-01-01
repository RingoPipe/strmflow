import http from 'node:http';
import type { AddressInfo, Socket } from 'node:net';

export interface StubOAuthCodeConfig {
  accessToken: string;
  refreshToken: string;
  scope: string;
  email: string;
  displayName?: string;
}

export interface StubDriveFile {
  id: string;
  name: string;
  mimeType: string;
  parents?: string[];
  size?: string;
  md5Checksum?: string;
  modifiedTime?: string;
  trashed?: boolean;
  driveId?: string;
}

export interface StubDriveChange {
  fileId: string;
  removed?: boolean;
  file?: StubDriveFile;
}

export interface StubDriveRoleCapabilities {
  canAddChildren?: boolean;
  canTrashChildren?: boolean;
  canDeleteChildren?: boolean;
  canManageMembers?: boolean;
  canRename?: boolean;
  canEdit?: boolean;
}

export interface StubGitHubRelease {
  tagName: string;
  htmlUrl: string;
  publishedAt: string;
  body: string;
  includeBinaryAsset?: boolean;
  includeChecksums?: boolean;
  checksumContent?: string;
}

export interface RecordedEmbyUpdate {
  path: string;
  updateType?: string;
}

export interface StubOpenListEntry {
  name: string;
  size?: number;
  is_dir: boolean;
  modified?: string;
  md5?: string;
}

export interface StubEmbyLibraryItem {
  Id: string;
  Name: string;
  Path: string;
  Type?: string;
}

export interface RecordedRequest {
  method: string;
  pathname: string;
  query: Record<string, string>;
  authorization?: string;
  body: string;
}

export interface UpstreamStubServer {
  baseUrl: string;
  requests: RecordedRequest[];
  embyUpdates: RecordedEmbyUpdate[];
  registerOAuthCode(code: string, cfg: StubOAuthCodeConfig): void;
  registerRefreshToken(refreshToken: string, cfg: Omit<StubOAuthCodeConfig, 'refreshToken'>): void;
  setDriveFiles(files: StubDriveFile[]): void;
  setDriveCapabilities(
    token: string,
    driveId: string,
    capabilities: StubDriveRoleCapabilities
  ): void;
  stageDriveChanges(changes: StubDriveChange[]): void;
  setGitHubRelease(release: StubGitHubRelease): void;
  setEmbyVirtualFolders(locations: string[]): void;
  setEmbyItems(items: StubEmbyLibraryItem[]): void;
  setOpenListTree(
    tree: Record<string, StubOpenListEntry[]>,
    opts?: { version?: string; requiredToken?: string }
  ): void;
  setProbeStatus(pathname: string, status: number): void;
  close(): Promise<void>;
}

function readRequestBody(req: http.IncomingMessage): Promise<string> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = [];
    req.on('data', (chunk: Buffer) => chunks.push(chunk));
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

function sendJson(res: http.ServerResponse, status: number, payload: unknown) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'content-length': Buffer.byteLength(body),
  });
  res.end(body);
}

function currentPlatformAssetName(tagName: string): string {
  const arch = process.arch === 'arm64' ? 'arm64' : 'amd64';
  if (process.platform === 'win32') {
    return `strmflow-${tagName}-windows-${arch}.zip`;
  }
  if (process.platform === 'darwin') {
    return `strmflow-${tagName}-macos-${arch}.tar.gz`;
  }
  return `strmflow-${tagName}-linux-${arch}.tar.gz`;
}

export async function startUpstreamStubServer(): Promise<UpstreamStubServer> {
  const oauthCodes = new Map<string, StubOAuthCodeConfig>();
  const refreshTokens = new Map<string, Omit<StubOAuthCodeConfig, 'refreshToken'>>();
  const tokenProfiles = new Map<string, { email: string; displayName: string; scope: string }>();
  const driveCapabilities = new Map<string, StubDriveRoleCapabilities>();
  const filesById = new Map<string, StubDriveFile>();
  const changeBatches = new Map<number, StubDriveChange[]>();
  let currentChangeToken = 1;
  let nextCreatedId = 1;
  let embyLocations = ['/media/strm'];
  let embyItems: StubEmbyLibraryItem[] = [];
  let openListTree: Record<string, StubOpenListEntry[]> = {};
  let openListVersion = 'v3.42.0';
  let openListRequiredToken = '';
  const probeStatuses = new Map<string, number>();

  let githubRelease: StubGitHubRelease = {
    tagName: 'v9.9.9',
    htmlUrl: 'https://github.com/RingoPipe/strmflow/releases/tag/v9.9.9',
    publishedAt: '2026-12-20T00:00:00Z',
    body: '## Highlights\n- Deterministic full-stack self-update verification\n- Zero external network traffic',
    includeBinaryAsset: true,
    includeChecksums: false,
  };

  const requests: RecordedRequest[] = [];
  const embyUpdates: RecordedEmbyUpdate[] = [];
  const activeSockets = new Set<Socket>();
  let baseUrl = '';
  let closePromise: Promise<void> | null = null;

  const server = http.createServer(async (req, res) => {
    try {
      const url = new URL(req.url || '/', 'http://127.0.0.1');
      const method = (req.method || 'GET').toUpperCase();
      const body = await readRequestBody(req);
      const query: Record<string, string> = {};
      url.searchParams.forEach((v, k) => {
        query[k] = v;
      });
      const authorization = req.headers.authorization;
      const bearerToken = authorization?.replace(/^Bearer\s+/i, '').trim() || '';

      requests.push({
        method,
        pathname: url.pathname,
        query,
        authorization,
        body,
      });

      // Google OAuth token endpoint
      if (method === 'POST' && url.pathname === '/token') {
        const params = new URLSearchParams(body);
        const grantType = params.get('grant_type') || '';
        if (grantType === 'authorization_code') {
          const code = params.get('code') || '';
          const cfg = oauthCodes.get(code);
          if (!cfg) {
            sendJson(res, 400, { error: 'invalid_grant', error_description: 'Unknown stub code' });
            return;
          }
          tokenProfiles.set(cfg.accessToken, {
            email: cfg.email,
            displayName: cfg.displayName || cfg.email,
            scope: cfg.scope,
          });
          refreshTokens.set(cfg.refreshToken, {
            accessToken: cfg.accessToken,
            scope: cfg.scope,
            email: cfg.email,
            displayName: cfg.displayName,
          });
          sendJson(res, 200, {
            access_token: cfg.accessToken,
            refresh_token: cfg.refreshToken,
            scope: cfg.scope,
            token_type: 'Bearer',
            expires_in: 3600,
          });
          return;
        }
        if (grantType === 'refresh_token') {
          const rt = params.get('refresh_token') || '';
          const cfg = refreshTokens.get(rt);
          if (!cfg) {
            sendJson(res, 400, {
              error: 'invalid_grant',
              error_description: 'Unknown stub refresh_token',
            });
            return;
          }
          tokenProfiles.set(cfg.accessToken, {
            email: cfg.email,
            displayName: cfg.displayName || cfg.email,
            scope: cfg.scope,
          });
          sendJson(res, 200, {
            access_token: cfg.accessToken,
            scope: cfg.scope,
            token_type: 'Bearer',
            expires_in: 3600,
          });
          return;
        }
        sendJson(res, 400, { error: 'unsupported_grant_type' });
        return;
      }

      // Google Drive user profile / about
      if (method === 'GET' && url.pathname === '/drive/v3/about') {
        const profile = tokenProfiles.get(bearerToken) || {
          email: 'stub-user@example.com',
          displayName: 'Stub User',
          scope: 'https://www.googleapis.com/auth/drive.readonly',
        };
        sendJson(res, 200, {
          user: {
            emailAddress: profile.email,
            displayName: profile.displayName,
          },
        });
        return;
      }

      if (method === 'GET' && url.pathname === '/oauth2/v2/userinfo') {
        const profile = tokenProfiles.get(bearerToken) || {
          email: 'stub-user@example.com',
          displayName: 'Stub User',
          scope: 'https://www.googleapis.com/auth/drive.readonly',
        };
        sendJson(res, 200, { email: profile.email, name: profile.displayName });
        return;
      }

      // Google Drive shared drives metadata / role probe
      if (method === 'GET' && url.pathname === '/drive/v3/drives') {
        sendJson(res, 200, { drives: [] });
        return;
      }

      const driveMatch = url.pathname.match(/^\/drive\/v3\/drives\/([^/]+)$/);
      if (method === 'GET' && driveMatch) {
        const driveId = decodeURIComponent(driveMatch[1]);
        const caps = driveCapabilities.get(`${bearerToken}:${driveId}`) ||
          driveCapabilities.get(`*:${driveId}`) || {
            canAddChildren: true,
            canTrashChildren: true,
            canDeleteChildren: false,
            canManageMembers: false,
          };
        sendJson(res, 200, {
          id: driveId,
          name: `Stub Drive ${driveId}`,
          capabilities: caps,
        });
        return;
      }

      // Google Drive changes API
      if (method === 'GET' && url.pathname === '/drive/v3/changes/startPageToken') {
        sendJson(res, 200, { startPageToken: String(currentChangeToken) });
        return;
      }

      if (method === 'GET' && url.pathname === '/drive/v3/changes') {
        const requestedToken = Number.parseInt(query.pageToken || '1', 10);
        const tokenNum = Number.isFinite(requestedToken) ? requestedToken : 1;
        const collected: StubDriveChange[] = [];
        for (let t = tokenNum; t < currentChangeToken; t += 1) {
          const batch = changeBatches.get(t);
          if (batch) {
            collected.push(...batch);
          }
        }
        sendJson(res, 200, {
          kind: 'drive#changeList',
          newStartPageToken: String(currentChangeToken),
          changes: collected.map((c) => ({
            kind: 'drive#change',
            type: 'file',
            fileId: c.fileId,
            removed: Boolean(c.removed),
            file: c.file,
          })),
        });
        return;
      }

      // Google Drive files list / create / get / update / delete
      if (url.pathname === '/drive/v3/files') {
        if (method === 'GET') {
          const allFiles = Array.from(filesById.values()).filter((f) => !f.trashed);
          const q = query.q || '';
          const parentMatch = q.match(/'([^']+)'\s+in\s+parents/);
          const filtered = parentMatch
            ? allFiles.filter((f) => (f.parents || []).includes(parentMatch[1]))
            : allFiles;
          sendJson(res, 200, { files: filtered });
          return;
        }
        if (method === 'POST') {
          const payload = body ? (JSON.parse(body) as Partial<StubDriveFile>) : {};
          const id = `stub-created-${nextCreatedId++}`;
          const created: StubDriveFile = {
            id,
            name: payload.name || 'Untitled',
            mimeType: payload.mimeType || 'application/vnd.google-apps.folder',
            parents: payload.parents || [],
            modifiedTime: '2026-12-20T00:00:00Z',
            trashed: false,
          };
          filesById.set(id, created);
          sendJson(res, 200, created);
          return;
        }
      }

      const fileMatch = url.pathname.match(/^\/drive\/v3\/files\/([^/]+)$/);
      if (fileMatch) {
        const fileId = decodeURIComponent(fileMatch[1]);
        if (method === 'GET') {
          const existing = filesById.get(fileId);
          const caps = driveCapabilities.get(`${bearerToken}:${fileId}`) ||
            driveCapabilities.get(`*:${fileId}`) || {
              canAddChildren: true,
              canTrashChildren: true,
              canEdit: true,
            };
          sendJson(res, 200, {
            id: fileId,
            name: existing?.name || `Folder ${fileId}`,
            mimeType: existing?.mimeType || 'application/vnd.google-apps.folder',
            parents: existing?.parents || [],
            size: existing?.size,
            trashed: existing?.trashed || false,
            capabilities: caps,
          });
          return;
        }
        if (method === 'PATCH') {
          const payload = body ? (JSON.parse(body) as Partial<StubDriveFile>) : {};
          const existing = filesById.get(fileId) || {
            id: fileId,
            name: fileId,
            mimeType: 'application/octet-stream',
          };
          const updated: StubDriveFile = { ...existing, ...payload, id: fileId };
          filesById.set(fileId, updated);
          sendJson(res, 200, updated);
          return;
        }
        if (method === 'DELETE') {
          filesById.delete(fileId);
          res.writeHead(204);
          res.end();
          return;
        }
      }

      // OpenList / Alist stub endpoints
      if (method === 'GET' && url.pathname === '/api/public/settings') {
        sendJson(res, 200, {
          code: 200,
          message: 'success',
          data: { version: openListVersion, site_title: 'Stub OpenList' },
        });
        return;
      }

      if (method === 'POST' && url.pathname === '/api/fs/list') {
        if (
          openListRequiredToken &&
          (req.headers.authorization || '').trim() !== openListRequiredToken
        ) {
          sendJson(res, 200, {
            code: 401,
            message: 'token is invalidated',
            data: null,
          });
          return;
        }
        const payload = body ? (JSON.parse(body) as { path?: string }) : {};
        const rawPath = (payload.path || '/').trim();
        const normalizedPath =
          rawPath === '' || rawPath === '/' ? '/' : rawPath.replace(/\/+$/, '');
        const entries = openListTree[normalizedPath] || [];
        sendJson(res, 200, {
          code: 200,
          message: 'success',
          data: {
            content: entries.map((e) => ({
              name: e.name,
              size: e.size ?? 0,
              is_dir: e.is_dir,
              modified: e.modified ?? '2026-12-20T00:00:00Z',
              hash_info: e.md5 ? { md5: e.md5 } : null,
            })),
            total: entries.length,
          },
        });
        return;
      }

      // HTTP HEAD/GET probe stub for 302 link auditing
      if ((method === 'HEAD' || method === 'GET') && probeStatuses.has(url.pathname)) {
        const status = probeStatuses.get(url.pathname) ?? 200;
        res.writeHead(status, { 'content-length': '0' });
        res.end();
        return;
      }

      // Emby / Jellyfin stub endpoints (Emby uses /emby/..., Jellyfin uses /... or /jellyfin/...)
      const embyPath = url.pathname.startsWith('/emby/')
        ? url.pathname.slice(5)
        : url.pathname.startsWith('/jellyfin/')
          ? url.pathname.slice(9)
          : url.pathname;
      if (method === 'GET' && embyPath === '/System/Info') {
        sendJson(res, 200, {
          ServerName: url.pathname.startsWith('/jellyfin/')
            ? 'Stub Jellyfin Server'
            : 'Stub Emby Server',
          Version: url.pathname.startsWith('/jellyfin/') ? '10.10.3' : '4.8.10.0',
          OperatingSystem: 'Linux',
        });
        return;
      }

      if (method === 'GET' && embyPath === '/Library/VirtualFolders') {
        sendJson(
          res,
          200,
          embyLocations.map((loc, idx) => ({
            Name: `Library ${idx + 1}`,
            ItemId: `lib-${idx + 1}`,
            Locations: [loc],
          }))
        );
        return;
      }

      if (method === 'GET' && embyPath === '/Library/SelectableMediaFolders') {
        sendJson(
          res,
          200,
          embyLocations.map((loc, idx) => ({
            Name: `Library ${idx + 1}`,
            Id: `lib-${idx + 1}`,
            SubFolders: [{ Name: `Sub ${idx + 1}`, Id: `sub-${idx + 1}`, Path: loc }],
          }))
        );
        return;
      }

      if (method === 'GET' && embyPath === '/Items') {
        const startIdx = Math.max(0, Number.parseInt(query.StartIndex || '0', 10) || 0);
        const limit = Math.max(1, Number.parseInt(query.Limit || '500', 10) || 500);
        const sliced = embyItems.slice(startIdx, startIdx + limit).map((item) => ({
          Type: 'Movie',
          ...item,
        }));
        sendJson(res, 200, { Items: sliced, TotalRecordCount: embyItems.length });
        return;
      }

      if (method === 'POST' && embyPath === '/Library/Media/Updated') {
        const parsed = body
          ? (JSON.parse(body) as { Updates?: Array<{ Path?: string; UpdateType?: string }> })
          : {};
        for (const u of parsed.Updates || []) {
          if (u.Path) {
            embyUpdates.push({ path: u.Path, updateType: u.UpdateType });
          }
        }
        res.writeHead(204);
        res.end();
        return;
      }

      if (method === 'POST' && /^\/Items\/[^/]+\/Refresh$/.test(embyPath)) {
        res.writeHead(204);
        res.end();
        return;
      }

      // GitHub Releases stub endpoints
      if (method === 'GET' && /^\/repos\/[^/]+\/[^/]+\/releases\/latest$/.test(url.pathname)) {
        const assetName = currentPlatformAssetName(githubRelease.tagName);
        const assets: Array<{ name: string; browser_download_url: string }> = [];
        if (githubRelease.includeBinaryAsset !== false) {
          assets.push({
            name: assetName,
            browser_download_url: `${baseUrl}/releases/download/${githubRelease.tagName}/${assetName}`,
          });
        }
        if (githubRelease.includeChecksums) {
          assets.push({
            name: 'SHA256SUMS.txt',
            browser_download_url: `${baseUrl}/releases/download/${githubRelease.tagName}/SHA256SUMS.txt`,
          });
        }
        sendJson(res, 200, {
          tag_name: githubRelease.tagName,
          html_url: githubRelease.htmlUrl,
          published_at: githubRelease.publishedAt,
          body: githubRelease.body,
          assets,
        });
        return;
      }

      if (method === 'GET' && url.pathname.endsWith('/SHA256SUMS.txt')) {
        const content =
          githubRelease.checksumContent ||
          '0000000000000000000000000000000000000000000000000000000000000000  mismatch.tar.gz\n';
        res.writeHead(200, {
          'content-type': 'text/plain; charset=utf-8',
          'content-length': Buffer.byteLength(content),
        });
        res.end(content);
        return;
      }

      if (method === 'GET' && url.pathname.startsWith('/releases/download/')) {
        const payload = Buffer.from('stub-binary-archive-content');
        res.writeHead(200, {
          'content-type': 'application/octet-stream',
          'content-length': payload.length,
        });
        res.end(payload);
        return;
      }

      sendJson(res, 404, { error: `Unhandled stub route: ${method} ${url.pathname}` });
    } catch (err) {
      sendJson(res, 500, { error: String(err) });
    }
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
  baseUrl = `http://127.0.0.1:${addr.port}`;

  return {
    baseUrl,
    requests,
    embyUpdates,
    registerOAuthCode(code, cfg) {
      oauthCodes.set(code, cfg);
    },
    registerRefreshToken(rt, cfg) {
      refreshTokens.set(rt, cfg);
    },
    setDriveFiles(files) {
      filesById.clear();
      for (const f of files) {
        filesById.set(f.id, f);
      }
    },
    setDriveCapabilities(token, driveId, capabilities) {
      driveCapabilities.set(`${token}:${driveId}`, capabilities);
    },
    stageDriveChanges(changes) {
      changeBatches.set(currentChangeToken, changes);
      for (const ch of changes) {
        if (ch.removed || ch.file?.trashed) {
          filesById.delete(ch.fileId);
        } else if (ch.file) {
          filesById.set(ch.file.id, ch.file);
        }
      }
      currentChangeToken += 1;
    },
    setGitHubRelease(release) {
      githubRelease = release;
    },
    setEmbyVirtualFolders(locations) {
      embyLocations = locations;
    },
    setEmbyItems(items) {
      embyItems = items;
    },
    setOpenListTree(tree, opts) {
      openListTree = tree;
      if (opts?.version) {
        openListVersion = opts.version;
      }
      openListRequiredToken = opts?.requiredToken ?? '';
    },
    setProbeStatus(pathname, status) {
      probeStatuses.set(pathname, status);
    },
    close() {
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
