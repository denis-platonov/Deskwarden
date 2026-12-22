//! Which boxes of another app's window take a login, and typing it there box
//! by box, whatever has the keyboard to begin with.
//!
//! The boxes are given the keyboard rather than a value: an app may not notice
//! a value it was handed, and leave its Sign in button off.

use std::time::Duration;

use deskwarden_core::key_plan::{run, Keyboard, Plan};

/// A box that takes words, as the window lists them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextBox {
    /// It hides what is typed.
    pub secret: bool,
    /// It has the keyboard.
    pub focused: bool,
    /// It says it is for searching.
    pub search: bool,
}

/// A window's boxes, in the order it lists them.
pub trait Form {
    /// `None` where the window could not be gone through to its end.
    fn boxes(&self) -> Option<Vec<TextBox>>;
    /// Asks for the keyboard to go to this one.
    fn aim(&self, at: usize);
    /// Selects what this one holds, for the typing to replace.
    fn select(&self, at: usize);
    /// Whether this one has the keyboard.
    fn has_keyboard(&self, at: usize) -> bool;
}

/// Where each half goes. The username's is missing where the window asks for
/// the password alone.
#[derive(Debug, PartialEq)]
struct Picked {
    username: Option<usize>,
    password: usize,
}

/// `None` where it would be a guess: no password box, or several, as when one
/// is being changed.
fn pick(boxes: &[TextBox]) -> Option<Picked> {
    let mut secret = (0..boxes.len()).filter(|&i| boxes[i].secret);
    let password = secret.next()?;
    if secret.next().is_some() {
        return None;
    }
    let takes_a_name = |i: &usize| !boxes[*i].secret && !boxes[*i].search;
    // The one the user is in, or else the last one before the password.
    let username = (0..boxes.len()).find(|i| takes_a_name(i) && boxes[*i].focused);
    Some(Picked { username: username.or_else(|| (0..password).rev().find(takes_a_name)), password })
}

/// What an app needs to move the keyboard.
const MOVES_IN: Duration = Duration::from_millis(500);

fn moved<K: Keyboard>(keys: &K, form: &dyn Form, at: usize) -> bool {
    let step = Duration::from_millis(50);
    (0..MOVES_IN.as_millis() / step.as_millis()).any(|_| {
        keys.wait(step);
        form.has_keyboard(at)
    })
}

/// Types each half into its own box. `None` where nothing was typed, and the
/// login may still be typed as it always was.
pub fn type_into_boxes<K: Keyboard>(
    keys: &K,
    form: &dyn Form,
    hwnd: isize,
    username: &Plan,
    password: &Plan,
) -> Option<Result<(), String>> {
    let picked = pick(&form.boxes()?)?;
    if let Some(at) = picked.username {
        form.aim(at);
        if !moved(keys, form, at) {
            return None;
        }
        form.select(at);
        if let Err(why) = run(keys, hwnd, username) {
            return Some(Err(why));
        }
    }
    form.aim(picked.password);
    if !moved(keys, form, picked.password) {
        // The password is typed nowhere but in its own box.
        return picked.username.map(|_| {
            Err("The username is filled in, but the password box didn\u{2019}t take the keyboard. Click it, then fill in the \
                 password alone."
                .into())
        });
    }
    form.select(picked.password);
    Some(run(keys, hwnd, password))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fill::tests::Keys;
    use crate::fill::Job;
    use std::cell::{Cell, RefCell};

    const NAME: TextBox = TextBox { secret: false, focused: false, search: false };
    const SECRET: TextBox = TextBox { secret: true, ..NAME };
    const SEARCH: TextBox = TextBox { search: true, ..NAME };

    fn at(one: TextBox) -> TextBox {
        TextBox { focused: true, ..one }
    }

    #[test]
    fn the_boxes_are_the_password_and_the_name_before_it() {
        let picks = |boxes: &[TextBox]| pick(boxes).map(|p| (p.username, p.password));
        assert_eq!(picks(&[SEARCH, NAME, SECRET]), Some((Some(1), 2)));
        assert_eq!(picks(&[NAME, NAME, at(SECRET), NAME]), Some((Some(1), 2)), "the nearest one before it");
        assert_eq!(picks(&[at(NAME), NAME, SECRET]), Some((Some(0), 2)), "the one the user is in");
        assert_eq!(picks(&[at(SEARCH), NAME, SECRET]), Some((Some(1), 2)), "never a search");
        assert_eq!(picks(&[SECRET]), Some((None, 0)));
        assert_eq!(picks(&[NAME, SECRET, SECRET]), None, "a password being changed");
        assert_eq!(picks(&[NAME, NAME]), None);
        assert_eq!(picks(&[]), None);
    }

    /// A window whose boxes take the keyboard, but for `stuck`.
    struct Window {
        boxes: Option<Vec<TextBox>>,
        stuck: Option<usize>,
        keyboard: Cell<Option<usize>>,
        aimed: RefCell<Vec<usize>>,
    }

    impl Form for Window {
        fn boxes(&self) -> Option<Vec<TextBox>> {
            self.boxes.clone()
        }

        fn aim(&self, at: usize) {
            self.aimed.borrow_mut().push(at);
            if self.stuck != Some(at) {
                self.keyboard.set(Some(at));
            }
        }

        fn select(&self, at: usize) {
            assert!(self.has_keyboard(at), "selected in a box that is not the one typed into");
        }

        fn has_keyboard(&self, at: usize) -> bool {
            self.keyboard.get() == Some(at)
        }
    }

    fn fill(boxes: Option<Vec<TextBox>>, stuck: Option<usize>) -> (Option<Result<(), String>>, String, Vec<usize>) {
        let window = Window { boxes, stuck, keyboard: Cell::new(None), aimed: RefCell::default() };
        let job = Job::login("ann", "pw").unwrap();
        let (username, password) = job.halves.as_ref().unwrap();
        let keys = Keys::seen(0..99);
        let went = type_into_boxes(&keys, &window, 7, username, password);
        (went, keys.typed(), window.aimed.into_inner())
    }

    #[test]
    fn each_half_is_typed_into_its_own_box() {
        assert_eq!(fill(Some(vec![SEARCH, NAME, at(SECRET)]), None), (Some(Ok(())), "annpw".into(), vec![1, 2]));
        assert_eq!(fill(Some(vec![SECRET]), None), (Some(Ok(())), "pw".into(), vec![0]));
    }

    #[test]
    fn the_password_is_typed_nowhere_else() {
        let (went, typed, _) = fill(Some(vec![NAME, SECRET]), Some(1));
        assert!(went.unwrap().is_err() && typed == "ann");
        // Nothing typed yet: the old way is still open.
        assert_eq!(fill(Some(vec![NAME, SECRET]), Some(0)).1, "");
        assert!(fill(Some(vec![NAME, SECRET]), Some(0)).0.is_none());
        assert!(fill(Some(vec![SECRET]), Some(0)).0.is_none());
        assert!(fill(None, None).0.is_none(), "half a window was gone by");
    }
}
