use super::super::detect::{cgroup_indicates_container, is_container_environment_from_signals};
use std::path::Path;

pub fn is_running_in_docker() -> bool {
    let docker_socket_env = std::env::var("STRMFLOW_DOCKER_SOCKET").ok();
    if docker_socket_env
        .as_deref()
        .is_some_and(|v| !v.trim().is_empty())
    {
        return true;
    }
    let dockerenv_exists = Path::new("/.dockerenv").exists();
    let containerenv_exists = Path::new("/run/.containerenv").exists();
    if dockerenv_exists || containerenv_exists {
        return true;
    }
    let cgroup_content = std::fs::read_to_string("/proc/1/cgroup")
        .ok()
        .filter(|c| cgroup_indicates_container(c))
        .or_else(|| std::fs::read_to_string("/proc/self/cgroup").ok());
    if cgroup_content
        .as_deref()
        .is_some_and(cgroup_indicates_container)
    {
        return true;
    }
    let mountinfo_content = std::fs::read_to_string("/proc/self/mountinfo").ok();
    is_container_environment_from_signals(
        dockerenv_exists,
        containerenv_exists,
        cgroup_content.as_deref(),
        mountinfo_content.as_deref(),
        docker_socket_env.as_deref(),
    )
}
