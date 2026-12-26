#!/usr/bin/env python3
"""Automated WCAG 2.2 SC 1.4.3 color-contrast audit across all 12 StrmFlow tabs
in all four themes (fog-light, mist-light, soft-graphite, carbon-dark) using Playwright + axe-core.
"""

import argparse
import json
import math
import os
import socket
import subprocess
import sys
import time
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Sequence

WEB_DIR = Path(__file__).resolve().parent.parent
DIST_DIR = WEB_DIR / "dist"
AXE_JS_PATH = WEB_DIR / "node_modules" / "axe-core" / "axe.min.js"

THEMES = ("fog-light", "mist-light", "soft-graphite", "carbon-dark")

TABS = [
    ("dashboard", "仪表盘"),
    ("accounts", "账号授权"),
    ("drives", "网盘与目录树"),
    ("files", "文件管理"),
    ("tasks", "同步任务"),
    ("workflows", "工作流编排"),
    ("records", "执行记录"),
    ("storage", "挂载与缓存"),
    ("emby", "媒体服务器"),
    ("notify", "消息与 Webhook"),
    ("settings", "系统设置"),
    ("logs", "运行日志"),
]

MOCK_CONFIG = {
    "auth": {"enabled": False, "username": "admin", "password": "", "api_token": ""},
    "server": {
        "public_url": "https://strmflow.example.com",
        "gd_webhook_path": "/gd-webhook",
        "gd_webhook_secret": "",
        "restrict_to_domain": False,
        "ssl_enabled": False,
        "ssl_cert_path": "",
        "ssl_key_path": "",
        "debounce_seconds": 5,
        "rclone_wait_seconds": 3,
        "fallback_poll_minutes": 15,
        "block_private_outbound": False,
        "outbound_allowlist": [],
    },
    "google": {
        "proxy_url": "",
        "qps_limit": 10,
        "list_delay_ms": 50,
        "personal_drive_alias": "MyDrive",
    },
    "oauth_draft": {
        "account_remark": "",
        "client_id": "",
        "client_secret": "",
        "redirect_uri": "http://127.0.0.1:8686/api/oauth/callback",
        "scope_mode": "readonly",
        "custom_scopes": [],
        "login_hint": "",
    },
    "logging": {
        "log_level": "info",
        "log_save_enabled": True,
        "log_dir": "./logs",
        "log_max_size_mb": 50,
        "cleanup_enabled": True,
        "retention_days": 14,
        "cleanup_cron": "0 3 * * *",
    },
    "mount_checks": [],
    "telegram": {
        "enabled": False,
        "bot_token": "",
        "chat_id": "",
        "user_whitelist": "",
        "use_google_proxy": False,
        "notify_realtime_strm": True,
        "notify_sync_task": True,
        "notify_circuit_breaker": True,
        "notify_emby_event": False,
        "filter_words": "",
    },
    "wechat": {
        "enabled": False,
        "mode": "webhook_bot",
        "corpid": "",
        "appsecret": "",
        "agentid": "",
        "touser": "@all",
        "proxy_url": "",
        "bot_webhook_key": "",
        "notify_realtime_strm": True,
        "notify_sync_task": True,
        "notify_circuit_breaker": True,
        "notify_emby_event": False,
        "filter_words": "",
    },
    "custom_notify": {
        "enabled": False,
        "name": "",
        "method": "POST",
        "url": "",
        "headers": {},
        "body_template": "",
    },
    "rclone_shared_mappings": [],
    "rclone_targets": [],
    "alist_targets": [],
    "emby_servers": [],
    "emby_webhook": {
        "callback_secret": "",
        "push_library_new_to_notify": False,
        "sync_delete_enabled": False,
        "sync_delete_exclude_dirs": "",
    },
    "outbound_webhooks": [],
    "strm_defaults": {
        "default_strm_output_root": "/strm",
        "default_strm_mode": "local",
        "default_cloud_link_type": "cd2",
        "default_cloud_base_url": "",
        "default_cloud_url_suffix": "",
        "default_strm_exts": "mkv,mp4,avi",
        "default_meta_exts": "nfo,jpg,png,srt,ass",
        "default_upload_whitelist": "",
        "default_exclude_keywords": "",
        "default_min_video_size_mb": 0,
    },
    "file_manager_roots": [],
}

MOCK_OVERVIEW = {
    "uptime_seconds": 911,
    "uptime_display": "15分 11秒",
    "total_accounts": 1,
    "total_drives": 1,
    "active_watches": 0,
    "total_indexed_nodes": 120,
    "total_tasks": 2,
    "enabled_tasks": 1,
    "pending_approvals": 2,
}

MOCK_ACTIVE_JOBS = [
    {
        "id": "job-run",
        "kind": "sync",
        "target_id": "task-1",
        "target_name": "Movies Sync",
        "action_label": "增量同步",
        "phase": "扫描目录中",
        "processed": 42,
        "total": 100,
        "state": "running",
        "can_pause": True,
        "can_cancel": True,
        "started_at": "2026-01-01T00:00:00Z",
        "elapsed_seconds": 18,
    },
    {
        "id": "job-pause",
        "kind": "drive_dedupe",
        "target_id": "drv-1",
        "target_name": "Media Team Drive",
        "action_label": "一键整合",
        "phase": "等待恢复",
        "processed": 10,
        "total": 50,
        "state": "paused",
        "can_pause": True,
        "can_cancel": True,
        "started_at": "2026-01-01T00:00:00Z",
        "elapsed_seconds": 45,
    },
]

MOCK_APPROVALS = [
    {
        "id": "batch-1",
        "task_id": "task-1",
        "task_name": "Movies Sync",
        "created_at": "2026-01-01T00:00:00Z",
        "reason": "净删除数量超过阈值 (250 > 200)",
        "delete_strm_paths": ["/data/strm/Movies/OldFilm.strm"],
        "delete_folder_paths": ["/data/strm/Movies/OldDir"],
    },
    {
        "id": "batch-2",
        "task_id": "task-1",
        "task_name": "Movies Sync",
        "created_at": "2026-01-01T00:05:00Z",
        "reason": "净删除比例超过阈值 (20% > 15%)",
        "delete_strm_paths": ["/data/strm/Movies/Legacy.strm"],
        "delete_folder_paths": [],
    },
]

MOCK_ACCOUNTS = [
    {
        "id": "acc-1",
        "name": "Primary OAuth",
        "email": "admin@example.com",
        "auth_type": "oauth",
        "client_id": "client-1.apps.googleusercontent.com",
        "client_secret": "secret-1",
        "refresh_token": "refresh-1",
        "oauth_scopes": "https://www.googleapis.com/auth/drive",
        "qps_limit": None,
        "enabled": True,
        "read_only_lock": False,
        "created_at": "2026-01-01T00:00:00Z",
    }
]

MOCK_DRIVES = [
    {
        "drive_id": "drv-1",
        "drive_name": "Media Team Drive",
        "remark": "",
        "account_id": "acc-1",
        "is_team_drive": True,
        "start_page_token": "tok-1",
        "watch_channel_id": "",
        "watch_resource_id": "",
        "watch_expiration": None,
        "total_nodes": 120,
        "last_full_sync_at": "2026-01-01T00:00:00Z",
        "last_inc_sync_at": None,
    }
]

MOCK_DRIVE_DUPLICATES = {
    "total_duplicate_groups": 1,
    "duplicate_dir_groups": 1,
    "duplicate_file_identical_groups": 0,
    "duplicate_file_mismatch_groups": 0,
    "duplicate_file_zero_groups": 0,
    "standalone_zero_byte_files": 2,
    "empty_dirs": 1,
    "account_read_only": False,
    "groups": [
        {
            "drive_id": "drv-1",
            "parent_id": "root",
            "parent_path": "/Movies",
            "name": "Sci-Fi",
            "is_dir": True,
            "count": 2,
            "node_ids": ["n-1", "n-2"],
            "conflict_kind": "dir_duplicate",
            "nodes": [
                {
                    "id": "n-1",
                    "size": 0,
                    "md5_checksum": "",
                    "modified_time": 1735689600,
                    "mime_type": "application/vnd.google-apps.folder",
                    "child_count": 3,
                },
                {
                    "id": "n-2",
                    "size": 0,
                    "md5_checksum": "",
                    "modified_time": 1735689660,
                    "mime_type": "application/vnd.google-apps.folder",
                    "child_count": 1,
                },
            ],
        }
    ],
}

MOCK_DEDUPE_REPORT = {
    "drive_id": "drv-1",
    "drive_name": "Media Team Drive",
    "dry_run": True,
    "duration_ms": 420,
    "dirs_merged": 3,
    "children_moved": 12,
    "duplicate_dirs_trashed": 3,
    "identical_files_trashed": 5,
    "mismatch_files_trashed": 2,
    "mismatch_files_renamed": 1,
    "mismatch_groups_skipped": 4,
    "zero_byte_files_trashed": 6,
    "empty_dirs_trashed": 7,
    "remaining_duplicate_groups": 2,
    "actions": [
        {
            "kind": "merge_dir",
            "path": "/Movies/Sci-Fi",
            "node_id": "n-1",
            "detail": "合并 2 个同名目录",
        },
        {
            "kind": "trash_identical_file",
            "path": "/Movies/Sci-Fi/Dune.mkv",
            "node_id": "n-2",
            "detail": "MD5 一致去重",
        },
        {
            "kind": "trash_older_file",
            "path": "/Movies/Sci-Fi/Arrival.mkv",
            "node_id": "n-3",
            "detail": "回收旧版本",
        },
        {
            "kind": "skip_mismatch",
            "path": "/Movies/Sci-Fi/BladeRunner.mkv",
            "node_id": "n-4",
            "detail": "体积差异跳过",
        },
    ],
    "errors": ["403 Forbidden: readonly file"],
}

MOCK_HISTORY = [
    [
        "2026-01-02T12:00:00Z",
        {
            "task_id": "task-1",
            "task_name": "Movies Sync",
            "mode": "full_local",
            "dry_run": True,
            "duration_ms": 4200,
            "strm_created": 5,
            "strm_updated": 2,
            "strm_deleted": 1,
            "folders_fast_deleted": 0,
            "meta_downloaded": 3,
            "meta_uploaded": 1,
            "meta_deleted_or_gc": 2,
            "duplicate_siblings_spared": 0,
            "wash_upgrades_refreshed": 0,
            "circuit_breaker_triggered": False,
            "pending_approval_id": None,
            "sample_actions": [
                "[+STRM] Movies/Dune.strm",
                "[-STRM] Movies/Old.strm",
                "[同名保护] Movies/Dup.strm",
            ],
            "errors": ["network timeout: upstream 504"],
        },
    ]
]

MOCK_FM_ROOTS = [
    {
        "id": "root-local-1",
        "name": "STRM 输出目录",
        "path": "/data/strm",
        "source": "strm",
        "read_only": False,
    }
]

MOCK_DASHBOARD_MEDIA = {
    "emby_connected": False,
    "emby_summaries": [],
    "latest_items": [],
    "today_added_count": 0,
    "today_deleted_count": 0,
    "recent_added": [],
    "recent_deleted": [],
}


def pick_free_port(env_port: str = "") -> int:
    raw = env_port.strip()
    if raw:
        try:
            port = int(raw)
        except ValueError as exc:
            raise ValueError(
                f"AUDIT_PORT must be an integer between 1 and 65535, got {env_port!r}"
            ) from exc
        if not (1 <= port <= 65535):
            raise ValueError(f"AUDIT_PORT must be between 1 and 65535, got {port}")
        return port
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def wait_for_server(url: str, proc: subprocess.Popen | None = None, timeout: float = 15.0) -> None:
    if not math.isfinite(timeout) or timeout <= 0:
        raise ValueError(f"timeout must be a positive finite number, got {timeout}")
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if proc is not None and proc.poll() is not None:
            stderr_output = ""
            if proc.stderr is not None:
                try:
                    stderr_output = proc.stderr.read().decode("utf-8", errors="replace").strip()
                except Exception:
                    stderr_output = ""
            detail = f": {stderr_output}" if stderr_output else ""
            raise RuntimeError(
                f"Preview server exited early with code {proc.returncode} before {url} became ready{detail}"
            )
        try:
            with urllib.request.urlopen(url, timeout=1) as resp:
                if resp.status == 200:
                    return
        except Exception:
            time.sleep(0.2)
    raise RuntimeError(f"Preview server did not start within {timeout}s at {url}")


def mock_api_route(route):
    url = route.request.url
    path = urllib.parse.urlsplit(url).path
    method = route.request.method
    if path.endswith("/api/overview"):
        payload = MOCK_OVERVIEW
    elif path.endswith("/api/config"):
        payload = MOCK_CONFIG
    elif path.endswith("/api/dashboard/media"):
        payload = MOCK_DASHBOARD_MEDIA
    elif path.endswith("/api/jobs/active"):
        payload = MOCK_ACTIVE_JOBS
    elif path.endswith("/api/approvals"):
        payload = MOCK_APPROVALS
    elif path.endswith("/api/accounts"):
        payload = MOCK_ACCOUNTS
    elif "/api/accounts/" in path and path.endswith("/discover-drives") and method == "POST":
        payload = {
            "email": "admin@example.com",
            "shared_drives": [
                {"id": "drv-1", "name": "Media Team Drive"},
                {"id": "drv-2", "name": "Anime Shared Drive"},
            ],
        }
    elif path.endswith("/api/drives"):
        payload = MOCK_DRIVES
    elif "/api/drives/" in path and path.endswith("/duplicates"):
        payload = MOCK_DRIVE_DUPLICATES
    elif "/api/drives/" in path and path.endswith("/dedupe") and method == "POST":
        payload = MOCK_DEDUPE_REPORT
    elif path.endswith("/api/pools"):
        payload = {
            "pools": [],
            "health": [],
            "drive_roles": [
                {
                    "account_id": "acc-1",
                    "drive_id": "drv-1",
                    "role": "no_access",
                    "can_trash_move": False,
                    "checked_at": "2026-01-01T00:00:00Z",
                    "error": "无访问权限",
                }
            ],
        }
    elif path.endswith("/api/logs/stream") or path.endswith("/api/events"):
        route.fulfill(status=200, content_type="text/event-stream", body=": ok\n\n")
        return
    elif path.endswith("/api/logs/files"):
        payload = []
    elif path.endswith("/api/history"):
        payload = MOCK_HISTORY
    elif path.endswith("/api/fm/roots"):
        payload = MOCK_FM_ROOTS
    elif path.endswith("/api/fm/list"):
        route.fulfill(
            status=500,
            content_type="application/json",
            body=json.dumps({"error": "目录读取失败：目标路径不可访问"}),
        )
        return
    elif path.endswith("/api/workflows"):
        payload = []
    elif path.endswith("/api/workflow-runs"):
        payload = []
    elif path.endswith("/api/records") or path.endswith("/api/sync-records") or path.endswith("/api/activity"):
        payload = []
    else:
        payload = []
    route.fulfill(
        status=200,
        content_type="application/json",
        body=json.dumps(payload),
    )


def run_axe_contrast(page, axe_source: str) -> list[dict]:
    has_axe = page.evaluate("() => typeof window.axe !== 'undefined'")
    if not has_axe:
        page.add_script_tag(content=axe_source)
    result = page.evaluate(
        """async () => {
            if (typeof document.getAnimations === 'function') {
                const finiteAnims = document.getAnimations().filter((anim) => {
                    const timing = anim.effect && typeof anim.effect.getTiming === 'function'
                        ? anim.effect.getTiming()
                        : null;
                    return timing && timing.iterations !== Infinity;
                });
                if (finiteAnims.length > 0) {
                    await Promise.race([
                        Promise.allSettled(finiteAnims.map((a) => a.finished)),
                        new Promise((r) => setTimeout(r, 600)),
                    ]);
                }
            }
            const res = await axe.run(document, {
                runOnly: { type: 'rule', values: ['color-contrast'] }
            });
            return res.violations;
        }"""
    )
    nodes = []
    for v in result:
        for n in v.get("nodes", []):
            nodes.append(
                {
                    "target": n.get("target", []),
                    "html": n.get("html", "")[:180],
                    "summary": n.get("failureSummary", ""),
                }
            )
    return nodes


def close_dialog(page) -> None:
    close_btn = page.locator("[role='dialog'] button[aria-label='关闭']").first
    if close_btn.count() > 0:
        close_btn.click()
    else:
        text_close = page.locator("[role='dialog'] button", has_text="关闭").first
        if text_close.count() > 0:
            text_close.click()
        else:
            page.keyboard.press("Escape")
    page.wait_for_timeout(250)
    discard_btn = page.locator(
        "[role='alertdialog'] button, [role='dialog'] button", has_text="放弃修改"
    ).first
    if discard_btn.count() > 0:
        discard_btn.click()
        page.wait_for_timeout(250)


def audit_extra_states(page, axe_source: str, theme: str, tab_key: str, screenshot_dir: str) -> list[dict]:
    extra_nodes = []
    if tab_key == "accounts":
        scan_btn = page.get_by_role("button", name="扫描共享盘").first
        if scan_btn.count() > 0:
            scan_btn.click()
            page.wait_for_selector("[role='dialog']", timeout=5000)
            page.wait_for_timeout(250)
            if screenshot_dir:
                out_path = Path(screenshot_dir) / f"discovered-drives-{theme}.png"
                page.screenshot(path=str(out_path), full_page=True)
            extra_nodes.extend(run_axe_contrast(page, axe_source))
            close_dialog(page)

        add_btn = page.get_by_role("button", name="添加 OAuth 账号").first
        if add_btn.count() > 0:
            add_btn.click()
            page.wait_for_selector("[role='dialog']", timeout=5000)
            page.wait_for_timeout(250)
            none_scope_btn = page.locator("[role='dialog']").get_by_role("button", name="不申请 Drive").first
            if none_scope_btn.count() > 0:
                none_scope_btn.click()
                page.wait_for_timeout(200)
            if screenshot_dir:
                out_path = Path(screenshot_dir) / f"oauth-scope-error-{theme}.png"
                page.screenshot(path=str(out_path), full_page=True)
            extra_nodes.extend(run_axe_contrast(page, axe_source))
            close_dialog(page)

        sa_tab = page.get_by_role("tab", name="批量导入 SA").first
        if sa_tab.count() > 0:
            sa_tab.click()
            page.wait_for_timeout(350)
            if screenshot_dir:
                out_path = Path(screenshot_dir) / f"accounts-import-sa-{theme}.png"
                page.screenshot(path=str(out_path), full_page=True)
            extra_nodes.extend(run_axe_contrast(page, axe_source))
    elif tab_key == "drives":
        edit_btn = page.locator("button[title*='编辑网盘']").first
        if edit_btn.count() > 0:
            edit_btn.click()
            page.wait_for_selector("[role='dialog']", timeout=5000)
            page.wait_for_timeout(250)
            name_input = page.locator("[role='dialog']").get_by_role("textbox", name="网盘名称").first
            if name_input.count() > 0:
                name_input.fill("Media Team Drive Renamed")
                page.wait_for_timeout(200)
            if screenshot_dir:
                out_path = Path(screenshot_dir) / f"edit-drive-warning-{theme}.png"
                page.screenshot(path=str(out_path), full_page=True)
            extra_nodes.extend(run_axe_contrast(page, axe_source))
            close_dialog(page)

        dup_tab = page.get_by_role("tab", name="重名检测与整合").first
        if dup_tab.count() > 0:
            dup_tab.click()
            page.wait_for_timeout(350)
            extra_nodes.extend(run_axe_contrast(page, axe_source))
            open_btn = page.get_by_role("button", name="一键整合（合并与去重）").first
            if open_btn.count() > 0:
                open_btn.click()
                page.wait_for_timeout(250)
                dry_btn = page.get_by_role("button", name="生成预览 (Dry-Run)").first
                if dry_btn.count() > 0:
                    dry_btn.click()
                    page.wait_for_timeout(350)
                if screenshot_dir:
                    out_path = Path(screenshot_dir) / f"dedupe-report-{theme}.png"
                    page.screenshot(path=str(out_path), full_page=True)
                extra_nodes.extend(run_axe_contrast(page, axe_source))
                close_dialog(page)
    elif tab_key == "records":
        detail_btn = page.get_by_role("button", name="Movies Sync").first
        if detail_btn.count() > 0:
            detail_btn.click()
            page.wait_for_timeout(250)
            extra_nodes.extend(run_axe_contrast(page, axe_source))
            close_dialog(page)
    return extra_nodes


def parse_args(argv: Sequence[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--port",
        default=os.environ.get("AUDIT_PORT", ""),
        help="Port for local vite preview server (defaults to AUDIT_PORT env or an ephemeral free port).",
    )
    parser.add_argument(
        "--screenshot-dir",
        default=os.environ.get("AUDIT_SCREENSHOT_DIR", ""),
        help="Optional directory to save full-page PNG screenshots (defaults to AUDIT_SCREENSHOT_DIR).",
    )
    parser.add_argument(
        "--output-json",
        default=os.environ.get("AUDIT_OUTPUT_JSON", ""),
        help="Optional path to write JSON violation report (defaults to AUDIT_OUTPUT_JSON).",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=15.0,
        help="Seconds to wait for preview server startup (default: 15.0).",
    )
    return parser.parse_args(argv)


def main(argv: Sequence[str] | None = None) -> int:
    args = parse_args(argv)

    if not math.isfinite(args.timeout) or args.timeout <= 0:
        print(f"ERROR: --timeout must be a positive finite number, got {args.timeout}", file=sys.stderr)
        return 2

    try:
        port = pick_free_port(args.port)
    except ValueError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2

    screenshot_dir = args.screenshot_dir.strip()
    if screenshot_dir:
        screenshot_path = Path(screenshot_dir)
        if screenshot_path.exists() and not screenshot_path.is_dir():
            print(f"ERROR: screenshot output path is not a directory: {screenshot_path}", file=sys.stderr)
            return 2

    out_json = args.output_json.strip()
    if out_json:
        out_json_path = Path(out_json)
        if out_json_path.exists() and out_json_path.is_dir():
            print(f"ERROR: JSON output path is a directory: {out_json_path}", file=sys.stderr)
            return 2

    if not AXE_JS_PATH.exists():
        print(f"ERROR: axe-core not found at {AXE_JS_PATH}", file=sys.stderr)
        return 2
    if not (DIST_DIR / "index.html").exists():
        print(
            f"ERROR: built frontend not found at {DIST_DIR}. Run 'pnpm run build' first.",
            file=sys.stderr,
        )
        return 2

    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print(
            "ERROR: playwright is required to run contrast audit. Install with: pip install playwright",
            file=sys.stderr,
        )
        return 2

    axe_source = AXE_JS_PATH.read_text(encoding="utf-8")
    if screenshot_dir:
        Path(screenshot_dir).mkdir(parents=True, exist_ok=True)

    base_url = f"http://127.0.0.1:{port}"

    proc = subprocess.Popen(
        [
            "node",
            "node_modules/vite/bin/vite.js",
            "preview",
            "--port",
            str(port),
            "--strictPort",
            "--host",
            "127.0.0.1",
        ],
        cwd=str(WEB_DIR),
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )

    try:
        wait_for_server(base_url, proc=proc, timeout=args.timeout)
        total_violations = 0
        report = {theme: {} for theme in THEMES}

        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True, args=["--no-sandbox"])
            context = browser.new_context(viewport={"width": 1440, "height": 900})
            page = context.new_page()
            page.route("**/api/**", mock_api_route)

            for theme in THEMES:
                page.goto(base_url, wait_until="networkidle")
                page.evaluate("(t) => localStorage.setItem('strmflow_theme', t)", theme)
                page.reload(wait_until="networkidle")
                page.wait_for_selector("nav[aria-label='主导航']", timeout=10000)

                for tab_key, tab_label in TABS:
                    btn = page.locator("aside nav[aria-label='主导航'] button", has_text=tab_label).first
                    btn.click()
                    page.wait_for_timeout(350)

                    if screenshot_dir and tab_key in ("dashboard", "logs"):
                        out_path = Path(screenshot_dir) / f"{tab_key}-{theme}.png"
                        page.screenshot(path=str(out_path), full_page=True)

                    nodes = run_axe_contrast(page, axe_source)
                    nodes.extend(audit_extra_states(page, axe_source, theme, tab_key, screenshot_dir))
                    report[theme][tab_key] = nodes
                    total_violations += len(nodes)
                    status = "PASS" if len(nodes) == 0 else f"FAIL ({len(nodes)})"
                    print(f"[{theme:13s}] {tab_key:10s} ({tab_label}): {status}")

            browser.close()

        if out_json:
            out_json_path = Path(out_json)
            out_json_path.parent.mkdir(parents=True, exist_ok=True)
            out_json_path.write_text(
                json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8", newline="\n"
            )

        print(f"\nTotal color-contrast violations: {total_violations}")
        if total_violations > 0:
            for theme in THEMES:
                for tab_key, nodes in report[theme].items():
                    if nodes:
                        print(f"\n--- {theme} / {tab_key} ({len(nodes)} violations) ---")
                        for n in nodes[:10]:
                            first_line = n["summary"].replace("\n", " | ")
                            print(f"  {n['target']} :: {n['html']}")
                            print(f"    -> {first_line[:200]}")
            return 1
        return 0
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=5)
        if proc.stderr is not None:
            proc.stderr.close()


if __name__ == "__main__":
    sys.exit(main())
