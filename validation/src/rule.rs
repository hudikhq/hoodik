use super::error::ValidationError;
use serde::Deserialize;

type Runner<T> = dyn Fn(&T, &mut ValidationError) + 'static;

pub struct Rule<T> {
    pub(crate) field: String,
    runner: Box<Runner<T>>,
}

impl<T> Rule<T>
where
    T: Clone + for<'de> Deserialize<'de>,
{
    pub fn new<F>(field_name: &str, runner: F) -> Self
    where
        F: Fn(&T, &mut ValidationError) + 'static,
    {
        Rule {
            field: field_name.to_string(),
            runner: Box::new(runner),
        }
    }

    pub(crate) fn handle(&self, item: &T, error: &mut ValidationError) {
        error.set_field_name(&self.field);
        (self.runner)(item, error);
    }
}
