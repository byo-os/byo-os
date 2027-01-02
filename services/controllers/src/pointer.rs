//! Which pointer a controller moves. A real one moves the mouse, as does a phone. The one on the screen has a pointer of its own, like the
//! trackpad of `byo-keyboard`, as the mouse can be what holds its stick.

use std::io::{self, Write};

use byo::emitter::Emitter;
use byo_kit::out::{flag, val};
use byo_kit::own_pointer;

const MOUSE: &str = "compositor:pointer";
const OWN: &str = "stick-pointer";

/// A place on a screen, and its ID
pub type Place = ((f64, f64), String);

#[derive(Debug, Default)]
pub struct Pointer {
    has_own: bool,
    /// Our own is there. After it was hidden, it goes on from where it was.
    is_shown: bool,
    is_made: bool,
}

impl Pointer {
    pub fn has_own(&self) -> bool {
        self.has_own
    }

    /// Use our own or the mouse. Whatever is pressed has to be released before.
    pub fn choose(&mut self, has_own: bool, em: &mut Emitter<impl Write>) -> io::Result<()> {
        if !has_own {
            self.hide(em)?;
        }
        self.has_own = has_own;
        Ok(())
    }

    /// The one that is moved and pressed now
    fn ready(
        &mut self,
        start: Option<&Place>,
        em: &mut Emitter<impl Write>,
    ) -> io::Result<&'static str> {
        if !self.has_own {
            return Ok(MOUSE);
        }
        if !std::mem::replace(&mut self.is_shown, true) {
            own_pointer::show(em, OWN)?;
            match start {
                Some((at, screen)) if !self.is_made => {
                    own_pointer::put(em, OWN, *at, Some(screen))?;
                }
                _ => em.message("point", OWN, &[val("dx", "0")])?,
            }
            self.is_made = true;
        }
        Ok(OWN)
    }

    /// `start` is where our own begins.
    pub fn go(
        &mut self,
        (x, y): (f64, f64),
        snaps: bool,
        start: Option<&Place>,
        em: &mut Emitter<impl Write>,
    ) -> io::Result<()> {
        let id = self.ready(start, em)?;
        let mut by = vec![val("dx", format!("{x:.2}")), val("dy", format!("{y:.2}"))];
        if snaps {
            by.extend([flag("shown"), flag("snap")]);
        }
        em.message("point", id, &by)
    }

    /// The stick was let go of.
    pub fn snap(&self, em: &mut Emitter<impl Write>) -> io::Result<()> {
        match (self.has_own, self.is_shown) {
            (true, false) => Ok(()),
            (true, true) => em.message("point", OWN, &[flag("snap")]),
            (false, _) => em.message("point", MOUSE, &[flag("snap")]),
        }
    }

    pub fn press(
        &mut self,
        button: &str,
        is_down: bool,
        start: Option<&Place>,
        em: &mut Emitter<impl Write>,
    ) -> io::Result<()> {
        let kind = if is_down { "press" } else { "release" };
        let id = self.ready(start, em)?;
        em.message(kind, id, &[val("button", button)])
    }

    /// Nobody uses it any more.
    pub fn hide(&mut self, em: &mut Emitter<impl Write>) -> io::Result<()> {
        if !self.has_own {
            return em.message("point", MOUSE, &[val("dx", "0")]);
        }
        match std::mem::take(&mut self.is_shown) {
            true => em.patch("pointer", OWN, &[flag("disabled")]),
            false => Ok(()),
        }
    }
}
