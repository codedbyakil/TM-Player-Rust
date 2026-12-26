//! Direct NDK `KeyEvent` D-pad mapper implementing `docs/agents/tv-keys.md`.
//! Zero heap allocations on every keypress or repeat.

use android_activity::input::{KeyAction, KeyEvent, Keycode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TvKey {
    Up,
    Down,
    Left,
    Right,
    Ok,
    OkLong,
    Back,
    Menu,
    Info,
    InfoLong,
    Search,
    PlayPause,
    Play,
    Pause,
    Stop,
    FastForward,
    Rewind,
    Next,
    Previous,
    ChannelUp,
    ChannelDown,
    PageUp,
    PageDown,
    Captions,
    AudioTrack,
    Char(char),
}

#[derive(Debug, Clone, Copy)]
pub struct InputTracker {
    ok_down_time_ns: i64,
    ok_long_fired: bool,
    info_down_time_ns: i64,
    info_long_fired: bool,
    last_arrow_time_ns: i64,
}

/// 1.5s long OK threshold on bare video picture (`docs/agents/tv-keys.md` WP-19).
pub const LONG_OK_NS: i64 = 1_500_000_000;
/// 600ms held Info threshold for Report stutter.
pub const LONG_INFO_NS: i64 = 600_000_000;
/// 150ms repeat gate to drop stale key repeats on slow TV remotes.
pub const REPEAT_GATE_NS: i64 = 150_000_000;

impl InputTracker {
    pub const fn new() -> Self {
        Self {
            ok_down_time_ns: 0,
            ok_long_fired: false,
            info_down_time_ns: 0,
            info_long_fired: false,
            last_arrow_time_ns: 0,
        }
    }

    pub fn translate(&mut self, event: &KeyEvent<'_>, now_ns: i64) -> Option<TvKey> {
        let code = event.key_code();
        let action = event.action();
        let repeat = event.repeat_count();

        match code {
            Keycode::DpadUp => self.arrow(TvKey::Up, action, repeat, now_ns),
            Keycode::DpadDown => self.arrow(TvKey::Down, action, repeat, now_ns),
            Keycode::DpadLeft => self.arrow(TvKey::Left, action, repeat, now_ns),
            Keycode::DpadRight => self.arrow(TvKey::Right, action, repeat, now_ns),
            Keycode::DpadCenter | Keycode::Enter | Keycode::NumpadEnter => match action {
                KeyAction::Down if repeat == 0 => {
                    self.ok_down_time_ns = now_ns;
                    self.ok_long_fired = false;
                    None
                }
                KeyAction::Down if !self.ok_long_fired && now_ns - self.ok_down_time_ns >= LONG_OK_NS => {
                    self.ok_long_fired = true;
                    Some(TvKey::OkLong)
                }
                KeyAction::Up => {
                    if self.ok_long_fired {
                        self.ok_long_fired = false;
                        None
                    } else {
                        Some(TvKey::Ok)
                    }
                }
                _ => None,
            },
            Keycode::Back | Keycode::Escape => {
                (action == KeyAction::Up).then_some(TvKey::Back)
            }
            Keycode::Menu => (action == KeyAction::Up).then_some(TvKey::Menu),
            Keycode::Info => match action {
                KeyAction::Down if repeat == 0 => {
                    self.info_down_time_ns = now_ns;
                    self.info_long_fired = false;
                    None
                }
                KeyAction::Down if !self.info_long_fired && now_ns - self.info_down_time_ns >= LONG_INFO_NS => {
                    self.info_long_fired = true;
                    Some(TvKey::InfoLong)
                }
                KeyAction::Up => {
                    if self.info_long_fired {
                        self.info_long_fired = false;
                        None
                    } else {
                        Some(TvKey::Info)
                    }
                }
                _ => None,
            },
            Keycode::Search => (action == KeyAction::Up).then_some(TvKey::Search),
            Keycode::MediaPlayPause => (action == KeyAction::Down && repeat == 0).then_some(TvKey::PlayPause),
            Keycode::MediaPlay => (action == KeyAction::Down && repeat == 0).then_some(TvKey::Play),
            Keycode::MediaPause => (action == KeyAction::Down && repeat == 0).then_some(TvKey::Pause),
            Keycode::MediaStop => (action == KeyAction::Down && repeat == 0).then_some(TvKey::Stop),
            Keycode::MediaFastForward => (action == KeyAction::Down).then_some(TvKey::FastForward),
            Keycode::MediaRewind => (action == KeyAction::Down).then_some(TvKey::Rewind),
            Keycode::MediaNext => (action == KeyAction::Down && repeat == 0).then_some(TvKey::Next),
            Keycode::MediaPrevious => (action == KeyAction::Down && repeat == 0).then_some(TvKey::Previous),
            Keycode::ChannelUp => (action == KeyAction::Down && repeat == 0).then_some(TvKey::ChannelUp),
            Keycode::ChannelDown => (action == KeyAction::Down && repeat == 0).then_some(TvKey::ChannelDown),
            Keycode::PageUp => (action == KeyAction::Down && repeat == 0).then_some(TvKey::PageUp),
            Keycode::PageDown => (action == KeyAction::Down && repeat == 0).then_some(TvKey::PageDown),
            Keycode::Captions => (action == KeyAction::Up).then_some(TvKey::Captions),
            Keycode::MediaAudioTrack => (action == KeyAction::Up).then_some(TvKey::AudioTrack),
            _ if action == KeyAction::Down && repeat == 0 => keycode_to_char(code).map(TvKey::Char),
            _ => None,
        }
    }

    #[inline]
    fn arrow(&mut self, key: TvKey, action: KeyAction, repeat: i32, now_ns: i64) -> Option<TvKey> {
        if action != KeyAction::Down {
            return None;
        }
        if repeat > 0 && now_ns - self.last_arrow_time_ns < REPEAT_GATE_NS {
            return None;
        }
        self.last_arrow_time_ns = now_ns;
        Some(key)
    }

    /// Ramp step for held Left/Right seeks (`RemoteQuirks.holdStepMs`): x1, x3 after 2s, x6 after 5s.
    pub fn ramp_seek_ms(hold_ms: u64, duration_ms: u64) -> i64 {
        let base = 10_000i64;
        let mult = if hold_ms >= 5_000 {
            6
        } else if hold_ms >= 2_000 {
            3
        } else {
            1
        };
        let cap = ((duration_ms / 200) as i64).clamp(10_000, 120_000);
        (base * mult).min(cap)
    }
}

fn keycode_to_char(code: Keycode) -> Option<char> {
    match code {
        Keycode::A => Some('a'), Keycode::B => Some('b'), Keycode::C => Some('c'),
        Keycode::D => Some('d'), Keycode::E => Some('e'), Keycode::F => Some('f'),
        Keycode::G => Some('g'), Keycode::H => Some('h'), Keycode::I => Some('i'),
        Keycode::J => Some('j'), Keycode::K => Some('k'), Keycode::L => Some('l'),
        Keycode::M => Some('m'), Keycode::N => Some('n'), Keycode::O => Some('o'),
        Keycode::P => Some('p'), Keycode::Q => Some('q'), Keycode::R => Some('r'),
        Keycode::S => Some('s'), Keycode::T => Some('t'), Keycode::U => Some('u'),
        Keycode::V => Some('v'), Keycode::W => Some('w'), Keycode::X => Some('x'),
        Keycode::Y => Some('y'), Keycode::Z => Some('z'),
        Keycode::Keycode0 => Some('0'), Keycode::Keycode1 => Some('1'),
        Keycode::Keycode2 => Some('2'), Keycode::Keycode3 => Some('3'),
        Keycode::Keycode4 => Some('4'), Keycode::Keycode5 => Some('5'),
        Keycode::Keycode6 => Some('6'), Keycode::Keycode7 => Some('7'),
        Keycode::Keycode8 => Some('8'), Keycode::Keycode9 => Some('9'),
        Keycode::Space => Some(' '),
        _ => None,
    }
}
