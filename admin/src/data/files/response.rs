use crate::data::files::stats::Stats;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Response {
    /// Available space in bytes to non-privileged users in the file system containing the provided path.
    pub available_space: u64,

    /// At most one aggregate row of non-folder files on the instance.
    pub stats: Vec<Stats>,

    /// Bytes of non-folder files. Equals the sum of `stats[].size`.
    pub total_size: i64,

    /// Number of non-folder files. Equals the sum of `stats[].count`.
    pub total_files: i64,
}
