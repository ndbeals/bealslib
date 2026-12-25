//! A value that a widget gives to the app and gets back, maybe late.

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Awaited<T> {
    /// Taken in or given out last.
    last: T,
    /// The app's value and those given out since, until the last comes back in. The others are late then.
    late: Vec<T>,
}

impl<T: Clone + PartialEq> Awaited<T> {
    pub(crate) fn new(last: T) -> Self {
        Awaited {
            last,
            late: Vec::new(),
        }
    }

    pub(crate) fn last(&self) -> &T {
        &self.last
    }

    /// What the app has, as far as it told.
    pub(crate) fn of_app(&self) -> &T {
        self.late.first().unwrap_or(&self.last)
    }

    /// Sees whether the last one came back.
    pub(crate) fn see(&mut self, value: &T) {
        if self.late.last() == Some(value) {
            self.late.clear();
        }
    }

    /// Follows the app's value, also an old one if what was here is `given_up`. Whether it did.
    pub(crate) fn take_in(&mut self, value: &T, given_up: bool) -> bool {
        self.see(value);
        let is_known = self.last == *value || self.late.contains(value);
        if is_known && !given_up {
            return false;
        }
        // Else another one, which the app made of it.
        *self = Awaited::new(value.clone());
        true
    }

    /// Whether it is a new one.
    pub(crate) fn give_out(&mut self, value: T) -> bool {
        if self.last == value {
            return false;
        }
        if self.late.is_empty() {
            self.late.push(self.last.clone());
        }
        self.late.retain(|other| *other != value);
        self.late.push(value.clone());
        self.last = value;
        true
    }

    /// As if the app had never been given another: it can be given the same again.
    pub(crate) fn take_back(&mut self) {
        *self = Awaited::new(self.of_app().clone());
    }
}
