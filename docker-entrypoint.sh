#!/bin/sh
set -eu

# Default to running strmflow when no command is given, or when flags are passed.
if [ "$#" -eq 0 ]; then
    set -- /usr/local/bin/strmflow
elif [ "${1#-}" != "$1" ]; then
    set -- /usr/local/bin/strmflow "$@"
fi

# Optional POSIX umask override (e.g. UMASK=002 or UMASK=000).
# Left unset by default so /app/data SQLite files keep standard container umask (022),
# while media output directories/files inherit ancestor permissions automatically.
if [ -n "${UMASK:-}" ]; then
    case "$UMASK" in
        [0-7][0-7][0-7]|[0-7][0-7][0-7][0-7])
            umask "$UMASK"
            ;;
        *)
            printf '[entrypoint] Error: UMASK must be a 3- or 4-digit octal value (got '\''%s'\'')\n' "$UMASK" >&2
            exit 1
            ;;
    esac
fi

# If already running as a non-root user (e.g. `docker run --user` or `runAsNonRoot`),
# execute directly without attempting chown or privilege drops.
if [ "$(id -u)" -ne 0 ]; then
    exec "$@"
fi

DATA_DIR="${STRMFLOW_DATA_DIR:-/app/data}"
DOCKER_SOCKET="${STRMFLOW_DOCKER_SOCKET:-/var/run/docker.sock}"
DEFAULT_UID=1000
DEFAULT_GID=1000
RESOLVED_SUPP_GROUPS=""

add_supp_group() {
    _gid="$1"
    case "$_gid" in
        ''|*[!0-9]*) return 0 ;;
    esac
    if [ "$_gid" -eq 0 ]; then
        return 0
    fi
    case ",${RESOLVED_SUPP_GROUPS}," in
        *",${_gid},"*) return 0 ;;
    esac
    if [ -n "$RESOLVED_SUPP_GROUPS" ]; then
        RESOLVED_SUPP_GROUPS="${RESOLVED_SUPP_GROUPS},${_gid}"
    else
        RESOLVED_SUPP_GROUPS="$_gid"
    fi
}

collect_supplementary_groups() {
    RESOLVED_SUPP_GROUPS=""
    for _g in $(id -G 2>/dev/null || true); do
        add_supp_group "$_g"
    done

    if [ -S "$DOCKER_SOCKET" ]; then
        _sock_info="$(stat -L -c '%g %A' "$DOCKER_SOCKET" 2>/dev/null || true)"
        if [ -n "$_sock_info" ]; then
            _sock_gid="${_sock_info%% *}"
            _sock_mode="${_sock_info#* }"
            case "$_sock_mode" in
                ?????w*)
                    add_supp_group "$_sock_gid"
                    ;;
            esac
        fi
    fi
}

can_write_as() {
    _uid="$1"
    _gid="$2"
    _path="$3"
    _groups="${4:-}"
    if [ -n "$_groups" ]; then
        setpriv --reuid="$_uid" --regid="$_gid" --groups="$_groups" -- test -w "$_path"
    else
        setpriv --reuid="$_uid" --regid="$_gid" --clear-groups -- test -w "$_path"
    fi
}

can_access_socket_as() {
    _uid="$1"
    _gid="$2"
    _path="$3"
    _groups="${4:-}"
    if [ -n "$_groups" ]; then
        setpriv --reuid="$_uid" --regid="$_gid" --groups="$_groups" -- test -r "$_path" \
            && setpriv --reuid="$_uid" --regid="$_gid" --groups="$_groups" -- test -w "$_path"
    else
        setpriv --reuid="$_uid" --regid="$_gid" --clear-groups -- test -r "$_path" \
            && setpriv --reuid="$_uid" --regid="$_gid" --clear-groups -- test -w "$_path"
    fi
}

exec_as() {
    _uid="$1"
    _gid="$2"
    _groups="$3"
    shift 3
    if [ -n "$_groups" ]; then
        exec setpriv --reuid="$_uid" --regid="$_gid" --groups="$_groups" -- "$@"
    else
        exec setpriv --reuid="$_uid" --regid="$_gid" --clear-groups -- "$@"
    fi
}

UNWRITABLE_DATA_PATH=""

check_data_dir_writable() {
    _check_uid="$1"
    _check_gid="$2"
    _check_groups="${3:-}"
    UNWRITABLE_DATA_PATH=""

    if ! can_write_as "$_check_uid" "$_check_gid" "$DATA_DIR" "$_check_groups"; then
        UNWRITABLE_DATA_PATH="$DATA_DIR"
        return 1
    fi

    for _db_file in "$DATA_DIR/strmflow.db" "$DATA_DIR/strmflow.db-wal" "$DATA_DIR/strmflow.db-shm"; do
        if [ -e "$_db_file" ] && ! can_write_as "$_check_uid" "$_check_gid" "$_db_file" "$_check_groups"; then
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
            printf '[entrypoint] Error: %s must be a non-negative integer (got '\''%s'\'')\n' "$_name" "$_val" >&2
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

    collect_supplementary_groups

    chown -- "$TARGET_UID:$TARGET_GID" /app 2>/dev/null || true
    mkdir -p -- "$DATA_DIR"
    CHOWN_FAILED=0
    if ! find "$DATA_DIR" \( ! -user "$TARGET_UID" -o ! -group "$TARGET_GID" \) -exec chown -h -- "$TARGET_UID:$TARGET_GID" {} + 2>/dev/null; then
        CHOWN_FAILED=1
    fi

    if ! check_data_dir_writable "$TARGET_UID" "$TARGET_GID" "$RESOLVED_SUPP_GROUPS"; then
        printf '[entrypoint] Error: %s is not writable by %s:%s; check host mount permissions or PUID/PGID.\n' \
            "$UNWRITABLE_DATA_PATH" "$TARGET_UID" "$TARGET_GID" >&2
        exit 1
    fi

    if [ "$CHOWN_FAILED" -eq 1 ]; then
        printf '[entrypoint] Warning: failed to chown %s to %s:%s, but %s and existing SQLite files are writable; continuing.\n' \
            "$DATA_DIR" "$TARGET_UID" "$TARGET_GID" "$DATA_DIR" >&2
    fi

    if [ -d /app/logs ]; then
        find /app/logs \( ! -user "$TARGET_UID" -o ! -group "$TARGET_GID" \) -exec chown -h -- "$TARGET_UID:$TARGET_GID" {} + 2>/dev/null || true
        if ! can_write_as "$TARGET_UID" "$TARGET_GID" /app/logs "$RESOLVED_SUPP_GROUPS"; then
            printf '[entrypoint] Warning: /app/logs is not writable by %s:%s; disk log files may fail to write. Check host mount permissions or PUID/PGID.\n' \
                "$TARGET_UID" "$TARGET_GID" >&2
        fi
    fi

    # Only chown /Media non-recursively if it is an empty directory (e.g. freshly
    # auto-created by Docker daemon on `docker compose up`). Never recurse into /Media
    # because it may contain large libraries or nested FUSE/rclone `:rslave` mounts.
    if [ -d /Media ]; then
        if [ -z "$(find /Media -mindepth 1 -maxdepth 1 -print -quit 2>/dev/null)" ]; then
            chown -- "$TARGET_UID:$TARGET_GID" /Media 2>/dev/null || true
        fi
        if ! can_write_as "$TARGET_UID" "$TARGET_GID" /Media "$RESOLVED_SUPP_GROUPS"; then
            printf '[entrypoint] Warning: /Media is not writable by %s:%s; check host mount permissions or PUID/PGID.\n' \
                "$TARGET_UID" "$TARGET_GID" >&2
        fi
    fi

    if [ -S "$DOCKER_SOCKET" ] && ! can_access_socket_as "$TARGET_UID" "$TARGET_GID" "$DOCKER_SOCKET" "$RESOLVED_SUPP_GROUPS"; then
        printf '[entrypoint] Warning: Docker socket %s is not accessible by %s:%s; in-panel Docker self-update will be unavailable. Check socket group permissions or configure group_add.\n' \
            "$DOCKER_SOCKET" "$TARGET_UID" "$TARGET_GID" >&2
    fi

    export HOME=/app
    # Replace shell with target process as PID 1 so SIGTERM/SIGINT are delivered directly.
    exec_as "$TARGET_UID" "$TARGET_GID" "$RESOLVED_SUPP_GROUPS" "$@"
fi

# Case 2: No PUID/PGID specified.
# Drop privileges to the default non-root user (1000:1000) when runtime mounts and any
# mounted Docker socket are accessible by it; otherwise keep root for backwards
# compatibility with existing root-owned bind mounts (./data, ./media, and nested FUSE
# :rslave mounts), root-only Docker sockets, and fresh `docker compose up` bind mounts
# created by the Docker daemon as root:root.
mkdir -p -- "$DATA_DIR"
collect_supplementary_groups

CAN_DROP=1
SOCKET_INACCESSIBLE=0
if ! check_data_dir_writable "$DEFAULT_UID" "$DEFAULT_GID" "$RESOLVED_SUPP_GROUPS"; then
    CAN_DROP=0
fi

if [ "$CAN_DROP" -eq 1 ] && [ -d /app/logs ]; then
    if ! can_write_as "$DEFAULT_UID" "$DEFAULT_GID" /app/logs "$RESOLVED_SUPP_GROUPS"; then
        CAN_DROP=0
    fi
fi

if [ "$CAN_DROP" -eq 1 ] && [ -d /Media ]; then
    if ! can_write_as "$DEFAULT_UID" "$DEFAULT_GID" /Media "$RESOLVED_SUPP_GROUPS"; then
        CAN_DROP=0
    fi
fi

if [ "$CAN_DROP" -eq 1 ] && [ -S "$DOCKER_SOCKET" ]; then
    if ! can_access_socket_as "$DEFAULT_UID" "$DEFAULT_GID" "$DOCKER_SOCKET" "$RESOLVED_SUPP_GROUPS"; then
        CAN_DROP=0
        SOCKET_INACCESSIBLE=1
    fi
fi

if [ "$CAN_DROP" -eq 1 ]; then
    export HOME=/app
    exec_as "$DEFAULT_UID" "$DEFAULT_GID" "$RESOLVED_SUPP_GROUPS" "$@"
fi

if [ "$SOCKET_INACCESSIBLE" -eq 1 ]; then
    printf '[entrypoint] Notice: Docker socket %s is not accessible by default non-root user (%s:%s); running as root for backwards compatibility. Adjust socket group permissions, configure group_add, or set PUID/PGID to run non-root.\n' \
        "$DOCKER_SOCKET" "$DEFAULT_UID" "$DEFAULT_GID" >&2
else
    printf '[entrypoint] Notice: mount(s) under %s, /app/logs, or /Media are not writable by default non-root user (%s:%s); running as root for backwards compatibility. Set PUID/PGID (or adjust host mount ownership) to run non-root.\n' \
        "$DATA_DIR" "$DEFAULT_UID" "$DEFAULT_GID" >&2
fi
exec "$@"
