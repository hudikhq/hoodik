//! Repository module for running query operations on files that will automatically filter
//! them for only the files where the user has the file shared with him.

use entity::{
    files, numeric::Numeric, user_files, ColumnTrait, ConnectionTrait,
    EntityTrait, Expr, Func, IntoCondition, JoinType, QueryFilter, QuerySelect, RelationTrait, Uuid,
};
use error::AppResult;

use crate::data::{app_file::AppFile, stats::Usage};

use super::Repository;

pub(crate) struct Query<'repository, T: ConnectionTrait> {
    repository: &'repository Repository<'repository, T>,
    user_id: Uuid,
}

impl<'repository, T> Query<'repository, T>
where
    T: ConnectionTrait,
{
    pub(crate) fn new(repository: &'repository Repository<'repository, T>, user_id: Uuid) -> Self {
        Self {
            repository,
            user_id,
        }
    }

    /// Get any kind of file for the user
    pub(crate) async fn get(&self, id: Uuid) -> AppResult<AppFile> {
        let file = self.repository.by_id(id, self.user_id).await?;

        Ok(file)
    }

    /// Sum all of the used space for the user so we can check if the user is over the quota limit
    pub(crate) async fn used_space(&self) -> AppResult<i64> {
        self.used_bytes_where(true).await
    }

    /// [`Self::used_space`] plus the growth reserved by this user's staged,
    /// not yet finalized content replacements, leaving out `exclude`.
    pub(crate) async fn used_space_with_pending(&self, exclude: Option<Uuid>) -> AppResult<i64> {
        let used = self.used_space().await?;
        let reserved = self
            .repository
            .reserved_pending_growth(Some(self.user_id), exclude)
            .await?;
        Ok(used.saturating_add(reserved))
    }

    async fn used_bytes_where(&self, is_owner: bool) -> AppResult<i64> {
        let user_id = self.user_id;

        let bytes = user_files::Entity::find()
            .select_only()
            .filter(user_files::Column::UserId.eq(user_id))
            .join(
                JoinType::InnerJoin,
                user_files::Relation::Files
                    .def()
                    .on_condition(move |left, _right| {
                        Expr::col((left, user_files::Column::UserId))
                            .eq(user_id)
                            .and(user_files::Column::IsOwner.eq(is_owner))
                            .into_condition()
                    }),
            )
            .column_as(files::Column::Size.sum(), "sum_of_size")
            .group_by(user_files::Column::UserId)
            .into_tuple::<Option<Numeric>>()
            .one(self.repository.connection())
            .await?;

        Ok(bytes
            .unwrap_or_default()
            .map(|numeric| numeric.into())
            .unwrap_or(0))
    }

    /// One aggregate of the files this user owns.
    ///
    /// `used_space` sums every owned row, folders included, which is what
    /// quota checks compare against. `total_size` and `total_files` count
    /// non-folder files only. The mime column is not selected and rows are
    /// not grouped by it.
    pub(crate) async fn stats(&self) -> AppResult<Usage> {
        let row = user_files::Entity::find()
            .select_only()
            .filter(user_files::Column::UserId.eq(self.user_id))
            .filter(user_files::Column::IsOwner.eq(true))
            .join(JoinType::InnerJoin, user_files::Relation::Files.def())
            .column_as(
                Expr::expr(Func::coalesce([
                    files::Column::Size.sum(),
                    Expr::val(0).into(),
                ])),
                "used_space",
            )
            .column_as(
                Expr::expr(Func::coalesce([
                    Func::sum(
                        Expr::case(
                            files::Column::Mime.ne("dir"),
                            Expr::col((files::Entity, files::Column::Size)),
                        )
                        .finally(0i64),
                    )
                    .into(),
                    Expr::val(0).into(),
                ])),
                "total_size",
            )
            .column_as(
                Expr::expr(Func::coalesce([
                    Func::sum(Expr::case(files::Column::Mime.ne("dir"), Expr::val(1)).finally(0))
                        .into(),
                    Expr::val(0).into(),
                ])),
                "total_files",
            )
            .into_model::<Usage>()
            .one(self.repository.connection())
            .await?;

        Ok(row.unwrap_or_default())
    }
}
