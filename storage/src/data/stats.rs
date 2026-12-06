use entity::{numeric::Numeric, DbErr, FromQueryResult, QueryResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stats {
    pub mime: String,
    pub size: i64,
    pub count: i64,
}

/// Owned-file aggregate from one query. Folders are included in `used_space`
/// and left out of `total_size` / `total_files`.
#[derive(Debug, Default)]
pub(crate) struct Usage {
    pub used_space: i64,
    pub total_size: i64,
    pub total_files: i64,
}

impl FromQueryResult for Usage {
    fn from_query_result(res: &QueryResult, _pre: &str) -> Result<Self, DbErr> {
        let used_space: Numeric = res.try_get_by("used_space")?;
        let total_size: Numeric = res.try_get_by("total_size")?;
        let total_files: Numeric = res.try_get_by("total_files")?;

        Ok(Self {
            used_space: used_space.into(),
            total_size: total_size.into(),
            total_files: total_files.into(),
        })
    }
}

/// `stats` is empty when the caller owns no non-folder files, and otherwise
/// one row labelled [`entity::STATS_AGGREGATE_MIME`]. The returned totals
/// equal the sum of that array.
pub(crate) fn response_stats(size: i64, count: i64) -> (Vec<Stats>, i64, i64) {
    if count == 0 {
        return (Vec::new(), 0, 0);
    }

    (
        vec![Stats {
            mime: entity::STATS_AGGREGATE_MIME.to_string(),
            size,
            count,
        }],
        size,
        count,
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    /// At most one aggregate row of non-folder files. Empty when there are none.
    pub stats: Vec<Stats>,
    /// Bytes of non-folder files the caller owns. Equals the sum of `stats[].size`.
    pub total_size: i64,
    /// Number of non-folder files the caller owns. Equals the sum of `stats[].count`.
    pub total_files: i64,
    /// Bytes stored by files the caller owns, counted against `quota`.
    /// Includes folders.
    pub used_space: i64,
    pub quota: Option<u64>,
}
