//! Playing and moving the playhead. The rest of the program uses `app.play()`, `app.pause()`, `app.seek()` and reads
//! `app.playhead`; what keeps the time behind that is only known here.
use crate::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use qedit_core::{Fps, Time};

/// Whether it plays, and how. The time comes from the engine; without one (in tests without a graphics card) a clock of its
/// own moves the playhead.
#[derive(Clone, Debug)]
pub struct Transport {
    playing: bool,
    rate: f64,
    /// Where playing began.
    from: Time,
    /// Stops here instead of at the end.
    until: Option<Time>,
    /// The time of the last frame, and the playhead as exact seconds.
    last: Option<(f64, f64)>,
}

impl Default for Transport {
    fn default() -> Transport {
        Transport { playing: false, rate: 1.0, from: Time::ZERO, until: None, last: None }
    }
}

impl Transport {
    pub fn playing(&self) -> bool {
        self.playing
    }
    /// 1 = normal, 2 = twice as fast, negative = backwards.
    pub fn rate(&self) -> f64 {
        self.rate
    }
}

impl App {
    /// Frames per second of the open sequence.
    pub fn fps(&self) -> Fps {
        self.ed.project().seq().fps
    }
    /// Plays from the playhead on, or from the start if it is at the end. With an in and an out mark only what is
    /// between them, if the playhead is there.
    pub fn play(&mut self) {
        self.play_at(1.0, None);
    }
    /// play() at another speed (negative = backwards) and up to a certain time.
    pub fn play_at(&mut self, rate: f64, until: Option<Time>) {
        let (start, end) = self.ed.project().seq().range();
        if rate > 0.0 && self.playhead >= end && until.is_none() {
            self.playhead = start;
        }
        if !self.transport.playing {
            self.transport.from = self.playhead;
        }
        self.transport = Transport { playing: true, rate, until, last: None, ..self.transport };
        self.sync_engine();
        if let Some(e) = self.engine() {
            if !e.playing() {
                e.seek(self.playhead);
            }
            e.play(rate, until);
        }
    }
    pub fn pause(&mut self) {
        if std::mem::replace(&mut self.transport.playing, false) {
            if let Some(e) = self.engine() {
                e.pause();
                self.playhead = self.fps().floor(e.position());
            }
            if self.settings.playback.stop_returns {
                self.playhead = self.transport.from;
            }
        }
        self.transport.rate = 1.0;
    }
    pub fn toggle_play(&mut self) {
        if self.transport.playing { self.pause() } else { self.play() }
    }
    /// Moves the playhead, to the start of a frame; also while playing.
    pub fn seek(&mut self, t: Time) {
        let t = self.fps().floor(t.max(Time::ZERO));
        if let Some(e) = self.engine().filter(|_| t != self.playhead) {
            e.seek(t);
            if self.settings.playback.scrub_sound {
                e.scrub_sound(t);
            }
        }
        self.playhead = t;
        self.transport.last = None;
    }
    /// J and L: from standing to normal speed, then twice as fast with every press; the other way it slows down first.
    /// The key for playing, as the settings want it.
    fn space(&mut self) {
        use crate::settings::SpaceKey;
        match self.settings.editing.space {
            SpaceKey::Around if !self.transport.playing() => drop(self.run("play-around")),
            SpaceKey::Return if !self.transport.playing() => {
                self.played_from = self.playhead;
                self.toggle_play();
            }
            SpaceKey::Return => {
                self.toggle_play();
                self.seek(self.played_from);
            }
            _ => self.toggle_play(),
        }
    }
    fn shuttle(&mut self, dir: f64) {
        let now = if self.transport.playing { self.transport.rate } else { 0.0 };
        let next = match now * dir {
            r if r >= 1.0 => (r * 2.0).min(8.0),
            r if r < -1.0 => r / 2.0,
            _ => 1.0,
        };
        self.play_at(next * dir, None);
    }
    /// Lets the clock run; once per frame.
    pub(crate) fn tick(&mut self, ctx: &egui::Context) {
        if !self.transport.playing {
            return;
        }
        if let Some(e) = self.engine() {
            // it wakes the interface for every picture
            if e.playing() {
                self.playhead = self.fps().floor(e.position());
            } else {
                self.pause(); // it has got to the end
            }
            return;
        }
        ctx.request_repaint();
        let now = ctx.input(|i| i.time);
        let Some((at, secs)) = self.transport.last else {
            self.transport.last = Some((now, self.playhead.secs()));
            return;
        };
        let mut secs = secs + (now - at) * self.transport.rate;
        let (start, end) = self.ed.project().seq().range();
        let end = self.transport.until.unwrap_or(end);
        if self.transport.rate > 0.0 && secs >= end.secs() {
            if self.settings.playback.repeat && self.transport.until.is_none() && end > start {
                secs = start.secs();
            } else {
                self.playhead = end;
                self.pause();
                return;
            }
        } else if secs < 0.0 {
            self.playhead = Time::ZERO;
            self.pause();
            return;
        }
        self.playhead = self.fps().floor(Time::from_secs(secs));
        self.transport.last = Some((now, secs));
    }
    /// The next or previous place where a clip starts or ends, or a mark.
    fn next_cut(&self, forward: bool) -> Option<Time> {
        let s = self.ed.project().seq();
        let cuts = s.clips().flat_map(|(_, c)| [c.start, c.end()]);
        let all = cuts.chain([Time::ZERO]).chain(s.mark_in).chain(s.mark_out);
        if forward {
            all.filter(|t| *t > self.playhead).min()
        } else {
            all.filter(|t| *t < self.playhead).max()
        }
    }
    fn step(&mut self, frames: i64) {
        self.pause();
        let fps = self.fps();
        self.seek(fps.time((fps.frame(self.playhead) + frames).max(0)));
    }
    fn jump(&mut self, secs: f64) {
        self.seek(self.playhead + Time::from_secs(secs));
    }
}

const fn cmd(
    id: &'static str,
    name: &'static str,
    at: u16,
    icon: Icon,
    keys: &'static [&'static str],
) -> Cmd {
    Cmd { id, name, menu: "Playback", at, icon: Some(icon), keys, on: |app| app.start.is_none(), ..Cmd::NEW }
}

pub const CMDS: &[Cmd] = &[
    Cmd {
        checked: Some(|app| app.transport.playing()),
        run: |app| app.space(),
        ..cmd("play", "Play or pause", 100, Icon::Play, &["Space", "Play key"])
    },
    Cmd {
        help: "Plays a few seconds before and after the playhead, to check a cut.",
        run: |app| {
            let (at, p) = (app.playhead, &app.settings.playback);
            let (before, after) = (Time::from_secs(p.pre_roll), Time::from_secs(p.post_roll));
            app.seek(at - before);
            app.play_at(1.0, Some(at + after));
        },
        ..cmd("play-around", "Play around", 105, Icon::PlayAround, &["Shift+Space"])
    },
    Cmd {
        help: "Plays backwards; every further press doubles the speed.",
        run: |app| app.shuttle(-1.0),
        ..cmd("play-back", "Play backwards", 110, Icon::Rewind, &["J"])
    },
    Cmd { run: |app| app.pause(), ..cmd("stop", "Stop", 111, Icon::Pause, &["K", "Stop key"]) },
    Cmd {
        help: "Plays; every further press doubles the speed.",
        run: |app| app.shuttle(1.0),
        ..cmd("play-faster", "Play faster", 112, Icon::FastForward, &["L"])
    },
    Cmd {
        help: "Starts again at the end, or at the out mark.",
        checked: Some(|app| app.settings.playback.repeat),
        run: |app| app.settings.playback.repeat ^= true,
        ..cmd("loop", "Loop", 120, Icon::Loop, &["Ctrl+L"])
    },
    Cmd {
        help: "Plays the small copies of large files, where there are some. Exports always use the originals.",
        checked: Some(|app| app.settings.playback.use_proxies),
        run: |app| app.settings.playback.use_proxies ^= true,
        ..cmd("use-proxies", "Use proxies", 130, Icon::Proxy, &[])
    },
    Cmd {
        repeat: true,
        run: |app| app.step(-1),
        ..cmd("frame-back", "One frame back", 200, Icon::StepBack, &["Comma"])
    },
    Cmd {
        repeat: true,
        run: |app| app.step(1),
        ..cmd("frame-forward", "One frame forward", 201, Icon::StepForward, &["Period"])
    },
    Cmd {
        repeat: true,
        run: |app| app.jump(-app.settings.editing.arrow_seconds),
        ..cmd("second-back", "One second back", 210, Icon::ArrowLeft, &["Left"])
    },
    Cmd {
        repeat: true,
        run: |app| app.jump(app.settings.editing.arrow_seconds),
        ..cmd("second-forward", "One second forward", 211, Icon::ArrowRight, &["Right"])
    },
    Cmd {
        repeat: true,
        run: |app| app.jump(-app.settings.editing.arrow_seconds_big),
        ..cmd("seconds-back", "Five seconds back", 212, Icon::ArrowLeft, &["Shift+Left"])
    },
    Cmd {
        repeat: true,
        run: |app| app.jump(app.settings.editing.arrow_seconds_big),
        ..cmd("seconds-forward", "Five seconds forward", 213, Icon::ArrowRight, &["Shift+Right"])
    },
    Cmd {
        repeat: true,
        run: |app| {
            if let Some(t) = app.next_cut(false) {
                app.seek(t);
            }
        },
        ..cmd("previous-cut", "Previous cut", 300, Icon::PrevCut, &["Up", "Previous key"])
    },
    Cmd {
        repeat: true,
        run: |app| {
            if let Some(t) = app.next_cut(true) {
                app.seek(t);
            }
        },
        ..cmd("next-cut", "Next cut", 301, Icon::NextCut, &["Down", "Next key"])
    },
    Cmd {
        help: "Goes to the in mark if there is one, then to the very start.",
        run: |app| {
            let start = app.ed.project().seq().range().0;
            app.seek(if app.playhead > start { start } else { Time::ZERO });
        },
        ..cmd("go-start", "Go to start", 310, Icon::JumpStart, &["Home"])
    },
    Cmd {
        help: "Goes to the out mark if there is one, then to the very end.",
        run: |app| {
            let (s, end) = (app.ed.project().seq(), app.ed.project().seq().range().1);
            let to = if app.playhead < end { end } else { s.end() };
            app.seek(to);
        },
        ..cmd("go-end", "Go to end", 311, Icon::JumpEnd, &["End"])
    },
    Cmd {
        help: "Type a time or a frame number, or +10 to go ten frames on.",
        run: |app| app.open(crate::dialogs::GoTo::default()),
        ..cmd("go-time", "Go to time…", 320, Icon::Clock, &["G"])
    },
];

#[cfg(test)]
mod tests {
    use crate::testing;
    use qedit_core::Time;

    #[test]
    fn the_shuttle_speeds_up_and_turns_around() {
        let mut app = testing::app(testing::sample());
        let mut rates = vec![];
        for dir in [1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0] {
            app.shuttle(dir);
            rates.push(app.transport.rate());
        }
        assert_eq!(rates, [1.0, 2.0, 4.0, 2.0, 1.0, -1.0, -2.0]);
        app.pause();
        assert_eq!(app.transport.rate(), 1.0);
    }

    #[test]
    fn cuts_and_ends_are_found() {
        let mut app = testing::app(testing::sample());
        app.run("next-cut");
        let first = app.playhead;
        assert!(first > Time::ZERO);
        app.run("next-cut");
        assert!(app.playhead > first);
        app.run("previous-cut");
        assert_eq!(app.playhead, first);
        app.run("go-end");
        assert!(app.playhead > first);
        app.run("go-start");
        assert_eq!(app.playhead, Time::ZERO);
        app.run("frame-forward");
        assert_eq!(app.playhead, app.fps().time(1));
    }
}
