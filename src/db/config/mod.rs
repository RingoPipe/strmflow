#![warn(clippy::too_many_lines)]

mod async_api;
mod init;
mod kv;
mod persistence;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;
