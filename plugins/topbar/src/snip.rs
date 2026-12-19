//! topbar: which capture hotkey the bar takes for itself (split out of run.rs; pure, so it can be tested on the host).
use crate::i18n::shortcuts::{Action, MOD_ALT, Shortcut};

const VK_SNAPSHOT: u32 = 0x2C; // PrtSc

/// The capture the bar makes instead of letting the key through.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Snip {
    Screen,
    Window,
    Region,
}

/// `no_snip`: the user asked the bar not to intercept the capture keys.
/// `explorer_up`: Explorer's taskbar runs, so it opens its own capture for the default PrtSc, unless `always`.
/// `shot`: the configured screenshot shortcut (`Action::BarScreenshot`, default `PrtSc`).
/// `snip`: the configured region snip shortcut (`Action::BarSnip`, default `Win+Shift+S`).
/// `down`: the key went down (the screenshot key is taken on both, its release included). `mods`: `i18n::shortcuts` modifier bits.
pub(crate) fn owned(no_snip: bool, explorer_up: bool, always: bool, shot: Shortcut, snip: Shortcut, mods: u32, vk: u32, down: bool) -> Option<Snip> {
    if no_snip {
        return None; // the user wants the keys to reach Windows and other capture tools
    }
    if snip.matches(mods, vk) && (down || vk == VK_SNAPSHOT) {
        return Some(Snip::Region);
    }
    if shot.is_none() {
        return None;
    }
    let prtsc = shot == Action::BarScreenshot.default();
    let window = |alt: bool| if alt { Snip::Window } else { Snip::Screen };
    if prtsc && vk == VK_SNAPSHOT && !explorer_up {
        return Some(window(mods & MOD_ALT != 0)); // nobody else takes PrtSc here, whatever is held with it
    }
    if prtsc && !always {
        return None;
    }
    if vk != shot.vk {
        return None;
    }
    if mods == shot.mods {
        Some(Snip::Screen)
    } else if mods == (shot.mods | MOD_ALT) {
        Some(Snip::Window)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::shortcuts::{MOD_CONTROL, MOD_SHIFT, MOD_WIN, NONE};

    const S: u32 = b'S' as u32;

    #[test]
    fn prtsc_is_ours_only_without_explorer_unless_asked() {
        let shot = Action::BarScreenshot.default();
        let snip = Action::BarSnip.default();
        assert_eq!(owned(false, false, false, shot, snip, 0, VK_SNAPSHOT, true), Some(Snip::Screen));
        assert_eq!(owned(false, false, false, shot, snip, 0, VK_SNAPSHOT, false), Some(Snip::Screen)); // the release too
        assert_eq!(owned(false, false, false, shot, snip, MOD_WIN, VK_SNAPSHOT, true), Some(Snip::Screen));
        assert_eq!(owned(false, true, false, shot, snip, 0, VK_SNAPSHOT, true), None);
        assert_eq!(owned(false, true, true, shot, snip, 0, VK_SNAPSHOT, true), Some(Snip::Screen));
        assert_eq!(owned(false, true, true, shot, snip, MOD_WIN, VK_SNAPSHOT, true), None); // Windows' own Win+PrtSc
    }

    #[test]
    fn alt_takes_the_window() {
        let shot = Action::BarScreenshot.default();
        let snip = Action::BarSnip.default();
        assert_eq!(owned(false, false, false, shot, snip, MOD_ALT, VK_SNAPSHOT, true), Some(Snip::Window));
        assert_eq!(owned(false, true, true, shot, snip, MOD_ALT, VK_SNAPSHOT, true), Some(Snip::Window));
    }

    #[test]
    fn a_key_of_ones_own_leaves_prtsc_alone_and_none_disables() {
        let custom = Shortcut::new(MOD_CONTROL, 0x70);
        let snip = Action::BarSnip.default();
        assert_eq!(owned(false, true, false, custom, snip, MOD_CONTROL, 0x70, true), Some(Snip::Screen));
        assert_eq!(owned(false, true, false, custom, snip, MOD_CONTROL | MOD_ALT, 0x70, true), Some(Snip::Window));
        assert_eq!(owned(false, true, false, custom, snip, 0, 0x70, true), None);
        assert_eq!(owned(false, false, false, custom, snip, 0, VK_SNAPSHOT, true), None);
        assert_eq!(owned(false, false, true, NONE, snip, 0, VK_SNAPSHOT, true), None);
    }

    #[test]
    fn win_shift_s_only_on_key_down_and_custom_snip_works() {
        let shot = Action::BarScreenshot.default();
        let snip = Action::BarSnip.default();
        assert_eq!(owned(false, true, false, shot, snip, MOD_WIN | MOD_SHIFT, S, true), Some(Snip::Region));
        assert_eq!(owned(false, true, false, shot, snip, MOD_WIN | MOD_SHIFT, S, false), None);
        assert_eq!(owned(false, true, false, shot, snip, MOD_SHIFT, S, true), None);
        assert_eq!(owned(false, true, false, shot, snip, MOD_WIN, S, true), None);
        assert_eq!(owned(false, true, false, shot, snip, MOD_WIN | MOD_SHIFT, b'X' as u32, true), None);

        let custom_snip = Shortcut::new(MOD_CONTROL | MOD_SHIFT, b'4' as u32);
        assert_eq!(owned(false, true, false, shot, custom_snip, MOD_CONTROL | MOD_SHIFT, b'4' as u32, true), Some(Snip::Region));
        assert_eq!(owned(false, true, false, shot, NONE, MOD_WIN | MOD_SHIFT, S, true), None);
    }

    #[test]
    fn no_snip_lets_all_through() {
        let shot = Action::BarScreenshot.default();
        let snip = Action::BarSnip.default();
        assert_eq!(owned(true, false, true, shot, snip, 0, VK_SNAPSHOT, true), None);
        assert_eq!(owned(true, true, false, shot, snip, MOD_WIN | MOD_SHIFT, S, true), None);
    }
}
