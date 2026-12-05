use serde::Deserialize;

pub struct Modifier<T> {
    runner: Box<dyn Fn(&mut T) + 'static>,
}

impl<T> Modifier<T>
where
    T: Clone + for<'de> Deserialize<'de>,
{
    pub fn new<F>(_field_name: &str, runner: F) -> Self
    where
        F: Fn(&mut T) + 'static,
    {
        Modifier {
            runner: Box::new(runner),
        }
    }

    pub(crate) fn handle(&self, item: &mut T) {
        (self.runner)(item);
    }
}
