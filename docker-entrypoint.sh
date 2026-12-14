#!/bin/sh
set -eu

# Default to running strmflow when no command is given, or when flags are passed.
if [ "$#" -eq 0 ]; then
    set -- /usr/local/bin/strmflow
elif [ "${1#-}" != "$1" ]; then
    set -- /usr/local/bin/strmflow "$@"
fi

# If already running as a non-root user (e.g. `docker run --user` or `runAsNonRoot`),
# execute directly without attempting chown or privilege drops.
if [ "$(id -u)" -ne 0 ]; then
    exec "$@"
fi

DATA_DIR="${STRMFLOW_DATA_DIR:-/app/data}"
DEFAULT_UID=1000
DEFAULT_GID=1000

can_write_as() {
    _uid="$1"
    _gid="$2"
    _path="$3"
    setpriv --reuid="$_uid" --regid="$_gid" --clear-groups -- test -w "$_path"
}

UNWRITABLE_DATA_PATH=""

check_data_dir_writable() {
    _check_uid="$1"
    _check_gid="$2"
    UNWRITABLE_DATA_PATH=""

    if ! can_write_as "$_check_uid" "$_check_gid" "$DATA_DIR"; then
        UNWRITABLE_DATA_PATH="$DATA_DIR"
        return 1
    fi

    for _db_file in "$DATA_DIR/strmflow.db" "$DATA_DIR/strmflow.db-wal" "$DATA_DIR/strmflow.db-shm"; do
        if [ -e "$_db_file" ] && ! can_write_as "$_check_uid" "$_check_gid" "$_db_file"; then
            UNWRITABLE_DATA_PATH="$_db_file"
            return 1
        fi
    done

    return 0
}

validate_id() {
    _name="$1"
    _val="$2"
    case "$_val" in
        ''|*[!0-9]*)
            echo "[entrypoint] Error: ${_name} must be a non-negative integer (got '${_val}')" >&2
            exit 1
            ;;
    esac
}

# Case 1: Explicit PUID and/or PGID configured by the user.
if [ -n "${PUID:-}" ] || [ -n "${PGID:-}" ]; then
    TARGET_UID="${PUID:-$DEFAULT_UID}"
    TARGET_GID="${PGID:-$TARGET_UID}"
    validate_id "PUID" "$TARGET_UID"
    validate_id "PGID" "$TARGET_GID"

    if [ "$TARGET_UID" -eq 0 ] && [ "$TARGET_GID" -eq 0 ]; then
        mkdir -p -- "$DATA_DIR"
        exec "$@"
    fi

    chown "$TARGET_UID:$TARGET_GID" /app 2>/dev/null || true
    mkdir -p -- "$DATA_DIR"
    CHOWN_FAILED=0
    if ! find "$DATA_DIR" \( ! -user "$TARGET_UID" -o ! -group "$TARGET_GID" \) -exec chown -h "$TARGET_UID:$TARGET_GID" {} + 2>/dev/null; then
        CHOWN_FAILED=1
    fi

    if ! check_data_dir_writable "$TARGET_UID" "$TARGET_GID"; then
        echo "[entrypoint] Error: ${UNWRITABLE_DATA_PATH} is not writable by ${TARGET_UID}:${TARGET_GID}; check host mount permissions or PUID/PGID." >&2
        exit 1
    fi

    if [ "$CHOWN_FAILED" -eq 1 ]; then
        echo "[entrypoint] Warning: failed to chown ${DATA_DIR} to ${TARGET_UID}:${TARGET_GID}, but ${DATA_DIR} and existing SQLite files are writable; continuing." >&2
    fi

    if [ -d /app/logs ]; then
        find /app/logs \( ! -user "$TARGET_UID" -o ! -group "$TARGET_GID" \) -exec chown -h "$TARGET_UID:$TARGET_GID" {} + 2>/dev/null || true
    fi

    # Only chown /Media non-recursively if it is an empty directory (e.g. freshly
    # auto-created by Docker daemon on `docker compose up`). Never recurse into /Media
    # because it may contain large libraries or nested FUSE/rclone `:rslave` mounts.
    if [ -d /Media ] && [ -z "$(ls -A /Media 2>/dev/null)" ]; then
        chown "$TARGET_UID:$TARGET_GID" /Media 2>/dev/null || true
    elif [ -d /Media ] && ! can_write_as "$TARGET_UID" "$TARGET_GID" /Media; then
        echo "[entrypoint] Warning: /Media is not writable by ${TARGET_UID}:${TARGET_GID}; check host mount permissions or PUID/PGID." >&2
    fi

    export HOME=/app
    # Replace shell with target process as PID 1 so SIGTERM/SIGINT are delivered directly.
    exec setpriv --reuid="$TARGET_UID" --regid="$TARGET_GID" --clear-groups -- "$@"
fi

# Case 2: No PUID/PGID specified.
# Drop privileges to the default non-root user (1000:1000) when runtime mounts are
# writable by it; otherwise keep root for backwards compatibility with existing
# root-owned bind mounts (./data, ./media, and nested FUSE :rslave mounts) and
# fresh `docker compose up` bind mounts created by the Docker daemon as root:root.
mkdir -p -- "$DATA_DIR"

CAN_DROP=1
if ! check_data_dir_writable "$DEFAULT_UID" "$DEFAULT_GID"; then
    CAN_DROP=0
fi

if [ "$CAN_DROP" -eq 1 ] && [ -d /app/logs ]; then
    if ! can_write_as "$DEFAULT_UID" "$DEFAULT_GID" /app/logs; then
        CAN_DROP=0
    fi
fi

if [ "$CAN_DROP" -eq 1 ] && [ -d /Media ]; then
    if ! can_write_as "$DEFAULT_UID" "$DEFAULT_GID" /Media; then
        CAN_DROP=0
    fi
fi

if [ "$CAN_DROP" -eq 1 ]; then
    export HOME=/app
    exec setpriv --reuid="$DEFAULT_UID" --regid="$DEFAULT_GID" --clear-groups -- "$@"
fi

echo "[entrypoint] Notice: mount(s) under ${DATA_DIR}, /app/logs, or /Media are not writable by default non-root user (${DEFAULT_UID}:${DEFAULT_GID}); running as root for backwards compatibility. Set PUID/PGID (or adjust host mount ownership) to run non-root." >&2
exec "$@"
