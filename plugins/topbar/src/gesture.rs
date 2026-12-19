//! Three-finger touchpad swipes, read from the touchpad's own contacts (touchpad.rs). Pure, so the rule is tested on the host.
//!
//! Windows runs its three-finger gestures in Explorer. With Explorer's taskbar hidden, "Show desktop" (swipe down) does nothing,
//! so the bar recognizes the swipe itself. A frame is the touching contacts at one moment, each as (x, y) in 0..1 of the pad.

/// What a frame asks the bar to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    ShowDesktop,
}

/// Which gestures Windows' touchpad setting gives the bar ("Three-finger gestures, Swipes").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Allow {
    pub desktop: bool,
}

impl Allow {
    /// `ThreeFingerSlideEnabled` under HKCU\...\PrecisionTouchPad: missing or 1 "Switch apps and show desktop" (the default),
    /// 2 "Switch desktops and show desktop"; 0 nothing, 3 audio, anything else a custom set, which Windows runs itself.
    pub(crate) fn from_slide_setting(v: Option<u32>) -> Allow {
        Allow { desktop: matches!(v, None | Some(1) | Some(2)) }
    }
}

/// How far the three fingers must travel, in parts of the pad, before the swipe counts.
const DOWN: f32 = 0.12;

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Idle,
    /// three fingers down at this centroid; no direction yet
    Armed(f32, f32),
    /// the gesture is decided (or is not ours): nothing more until every finger is lifted
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tracker {
    state: State,
}

impl Default for Tracker {
    fn default() -> Self {
        Tracker { state: State::Idle }
    }
}

fn centroid(pts: &[(f32, f32)]) -> (f32, f32) {
    let n = pts.len() as f32;
    let (x, y) = pts.iter().fold((0.0, 0.0), |(ax, ay), &(x, y)| (ax + x, ay + y));
    (x / n, y / n)
}

impl Tracker {
    /// Feeds one frame of touching contacts; returns what the bar should do, at most once per gesture.
    pub(crate) fn frame(&mut self, pts: &[(f32, f32)], allow: Allow) -> Option<Act> {
        match (self.state, pts.len()) {
            (_, 0) => self.state = State::Idle,
            // four or more fingers are Windows' own (desktops, Task View): not ours until all are lifted
            (_, n) if n > 3 => self.state = State::Done,
            (State::Idle, 3) => {
                let (x, y) = centroid(pts);
                self.state = State::Armed(x, y);
            }
            (State::Armed(x0, y0), 3) => {
                let (x, y) = centroid(pts);
                let (dx, dy) = (x - x0, y - y0);
                if dy.abs() >= DOWN && dy.abs() > dx.abs() {
                    self.state = State::Done;
                    // y grows downwards on the pad; up is Task View, which Windows still shows by itself
                    if dy > 0.0 && allow.desktop {
                        return Some(Act::ShowDesktop);
                    }
                } else if dx.abs() >= DOWN && dx.abs() > dy.abs() {
                    self.state = State::Done; // switching apps stays Windows' for now
                }
            }
            // a finger lifted or landed for a frame (the pad reports such blips mid-swipe): keep the start point
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Allow = Allow { desktop: true };

    fn three(x: f32, y: f32) -> [(f32, f32); 3] {
        [(x - 0.1, y), (x, y + 0.02), (x + 0.1, y)]
    }

    fn swipe(t: &mut Tracker, to: (f32, f32), allow: Allow) -> Vec<Act> {
        let mut out = vec![];
        for i in 0..=10 {
            let f = i as f32 / 10.0;
            out.extend(t.frame(&three(0.5 + to.0 * f, 0.4 + to.1 * f), allow));
        }
        out.extend(t.frame(&[], allow));
        out
    }

    #[test]
    fn three_finger_swipe_down_shows_the_desktop_once() {
        let mut t = Tracker::default();
        assert_eq!(swipe(&mut t, (0.0, 0.4), ALL), vec![Act::ShowDesktop]);
        // and again on the next swipe (desktop::toggle brings the windows back)
        assert_eq!(swipe(&mut t, (0.02, 0.3), ALL), vec![Act::ShowDesktop]);
    }

    #[test]
    fn up_sideways_short_and_still_do_nothing() {
        let mut t = Tracker::default();
        assert!(swipe(&mut t, (0.0, -0.3), ALL).is_empty()); // Task View: Windows'
        assert!(swipe(&mut t, (0.4, 0.05), ALL).is_empty());
        assert!(swipe(&mut t, (0.0, 0.05), ALL).is_empty()); // a three-finger tap barely moves
        assert!(swipe(&mut t, (0.0, 0.0), ALL).is_empty());
    }

    #[test]
    fn four_fingers_and_two_fingers_are_not_ours() {
        let mut t = Tracker::default();
        let four = |y: f32| [(0.2, y), (0.4, y), (0.6, y), (0.8, y)];
        for i in 0..10 {
            assert_eq!(t.frame(&four(0.3 + i as f32 * 0.05), ALL), None);
        }
        t.frame(&[], ALL);
        for i in 0..10 {
            assert_eq!(t.frame(&[(0.4, 0.3 + i as f32 * 0.05), (0.6, 0.3 + i as f32 * 0.05)], ALL), None); // scrolling
        }
    }

    #[test]
    fn a_fourth_finger_mid_gesture_hands_it_to_windows() {
        let mut t = Tracker::default();
        t.frame(&three(0.5, 0.3), ALL);
        t.frame(&[(0.1, 0.3), (0.3, 0.3), (0.5, 0.3), (0.7, 0.3)], ALL);
        assert_eq!(t.frame(&three(0.5, 0.8), ALL), None);
    }

    #[test]
    fn a_one_frame_blip_keeps_the_start_point() {
        let mut t = Tracker::default();
        t.frame(&three(0.5, 0.3), ALL);
        t.frame(&[(0.4, 0.35), (0.5, 0.35)], ALL);
        assert_eq!(t.frame(&three(0.5, 0.5), ALL), Some(Act::ShowDesktop));
    }

    #[test]
    fn the_touchpad_setting_decides() {
        assert!(Allow::from_slide_setting(None).desktop);
        assert!(Allow::from_slide_setting(Some(1)).desktop);
        assert!(Allow::from_slide_setting(Some(2)).desktop);
        for off in [0, 3, 0xFFFF] {
            assert!(!Allow::from_slide_setting(Some(off)).desktop);
        }
        let mut t = Tracker::default();
        assert!(swipe(&mut t, (0.0, 0.4), Allow::default()).is_empty());
    }
}
