mod case_insensitive;
mod lookup_key;
mod lookup_set;
mod platform;

pub use case_insensitive::{
    component_eq_case_insensitive, path_eq_or_starts_with_case_insensitive,
};
#[cfg(test)]
pub(super) use case_insensitive::{
    path_eq_case_insensitive, path_strictly_within_case_insensitive,
};
pub use lookup_key::{path_lookup_key, path_lookup_key_for_mode, PathLookupKey, PathLookupMode};
pub use lookup_set::PathLookupSet;
pub use platform::{path_eq, path_eq_or_starts_with, path_strictly_within};
