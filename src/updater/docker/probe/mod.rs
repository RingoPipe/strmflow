mod container_id;
mod env;
mod runtime;
#[cfg(all(unix, test))]
mod tests;

pub use env::is_running_in_docker;
pub use runtime::probe_docker_runtime;
