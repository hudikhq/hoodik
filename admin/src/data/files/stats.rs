use entity::{numeric::Numeric, DbErr, FromQueryResult, QueryResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stats {
    pub mime: String,
    pub size: i64,
    pub count: i64,
}

#[derive(Debug, Default)]
pub(crate) struct Aggregate {
    pub size: i64,
    pub count: i64,
}

impl FromQueryResult for Aggregate {
    fn from_query_result(res: &QueryResult, _pre: &str) -> Result<Self, DbErr> {
        let size: Numeric = res.try_get_by("size")?;
        let count: Numeric = res.try_get_by("count")?;

        Ok(Self {
            size: size.into(),
            count: count.into(),
        })
    }
}

/// Empty when there are no non-folder files. Otherwise one row labelled
/// [`entity::STATS_AGGREGATE_MIME`].
pub(crate) fn aggregate_rows(row: Option<Aggregate>) -> Vec<Stats> {
    let Some(row) = row else {
        return Vec::new();
    };
    if row.count == 0 {
        return Vec::new();
    }

    vec![Stats {
        mime: entity::STATS_AGGREGATE_MIME.to_string(),
        size: row.size,
        count: row.count,
    }]
}

pub(crate) fn totals(stats: &[Stats]) -> (i64, i64) {
    (
        stats.iter().map(|stat| stat.size).sum(),
        stats.iter().map(|stat| stat.count).sum(),
    )
}
