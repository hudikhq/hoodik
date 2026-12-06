use crate::data::files::stats::Stats;
use serde::Serialize;

use super::user::User;

#[derive(Debug, Serialize)]
pub struct Response {
    /// The user.
    pub user: User,

    /// At most one aggregate row of non-folder files this user owns.
    pub stats: Vec<Stats>,

    /// Bytes of non-folder files this user owns. Equals the sum of `stats[].size`.
    pub total_size: i64,

    /// Number of non-folder files this user owns. Equals the sum of `stats[].count`.
    pub total_files: i64,
}
