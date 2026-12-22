pub(super) fn cgroup_indicates_container(cgroup: &str) -> bool {
    const MARKERS: &[&str] = &[
        "docker",
        "containerd",
        "kubepods",
        "libpod",
        "podman",
        "crio",
    ];
    cgroup
        .lines()
        .any(|line| MARKERS.iter().any(|marker| line.contains(marker)))
}

fn mountinfo_indicates_container(mountinfo: &str) -> bool {
    const ROOT_STORAGE_MARKERS: &[&str] = &[
        "/docker/",
        "/overlay2/",
        "/containers/storage/",
        "/containerd/",
        "/crio/",
        "/libpod/",
        "/podman/",
    ];
    const CONTAINER_MOUNT_MARKERS: &[&str] = &[
        "/docker/containers/",
        "/containers/storage/",
        "/overlay-containers/",
        "/containerd/",
        "/crio/",
        "/libpod/",
        "/sandboxes/",
        "/kubepods/",
        "/pods/",
    ];

    for line in mountinfo.lines() {
        let Some((prefix, suffix)) = line.split_once(" - ") else {
            continue;
        };
        let mut fields = prefix.split_whitespace();
        let (_id, _parent, _dev, Some(root), Some(mount_point)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };

        if matches!(mount_point, "/.dockerenv" | "/run/.containerenv") {
            return true;
        }
        if matches!(
            mount_point,
            "/etc/hosts" | "/etc/hostname" | "/etc/resolv.conf" | "/dev/shm"
        ) && CONTAINER_MOUNT_MARKERS
            .iter()
            .any(|marker| root.contains(marker))
        {
            return true;
        }
        if mount_point == "/"
            && ROOT_STORAGE_MARKERS
                .iter()
                .any(|marker| root.contains(marker) || suffix.contains(marker))
        {
            return true;
        }
    }
    false
}

pub(crate) fn is_container_environment_from_signals(
    dockerenv_exists: bool,
    containerenv_exists: bool,
    cgroup_content: Option<&str>,
    mountinfo_content: Option<&str>,
    docker_socket_env: Option<&str>,
) -> bool {
    if docker_socket_env.is_some_and(|v| !v.trim().is_empty()) {
        return true;
    }
    if dockerenv_exists || containerenv_exists {
        return true;
    }
    if cgroup_content.is_some_and(cgroup_indicates_container) {
        return true;
    }
    mountinfo_content.is_some_and(mountinfo_indicates_container)
}
