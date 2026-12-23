//! Brings the microphone and headphones back: when one breaks (an unplugged headset, another
//! Windows default), they are opened again, and once a missing device is there, it is used again.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use acre2_voice_client::audio::{AudioDevice, DeviceEvent, DeviceList};

/// Windows needs a moment to sort itself out after a device came or went.
const SETTLE: Duration = Duration::from_secs(1);
const CHECK: Duration = Duration::from_secs(3);
/// A device that failed this often gets a pause: a minute, then two, then four. Opening devices
/// also interrupts the ones that work.
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(60);
/// Breaking sooner than this counts as a failure.
const STABLE: Duration = Duration::from_secs(10);

/// The microphone, or the headphones.
#[derive(Debug, Default)]
struct Side {
    /// Id of the device in use, and since when.
    open: Option<(String, Instant)>,
    broke: bool,
    /// How often a device was tried without lasting, and when last.
    tried: HashMap<String, (u32, Instant)>,
}

impl Side {
    fn event(&mut self, opened: Option<&String>, now: Instant) {
        if opened.is_none() && let Some((id, since)) = &self.open {
            self.broke = true;
            if now.duration_since(*since) >= STABLE {
                self.tried.remove(id);
            }
        }
        self.open = opened.map(|id| (id.clone(), now));
    }

    fn uses(&self, id: &str) -> bool {
        self.open.as_ref().is_some_and(|(o, _)| o == id)
    }

    /// Whether something isn't as it should be, so looking for devices is worth it.
    fn unsettled(&self, wanted: Option<&str>) -> bool {
        self.broke || self.open.is_none() || wanted.is_some_and(|w| !self.uses(w))
    }

    /// Whether to open a device, and whether that is the chosen one or Windows' default.
    fn plan(
        &mut self,
        devices: &[AudioDevice],
        default: Option<&AudioDevice>,
        wanted: Option<&str>,
        now: Instant,
    ) -> (bool, bool) {
        self.tried.retain(|id, _| devices.iter().chain(default).any(|d| d.id == *id));
        let ready = |d: &&AudioDevice| {
            self.tried.get(&d.id).is_none_or(|(n, last)| {
                *n < TRIES || now.duration_since(*last) >= PAUSE * 2u32.pow((*n - TRIES).min(10))
            })
        };
        let chosen = devices
            .iter()
            .find(|d| wanted.is_some_and(|w| w == d.id || w == d.name))
            .filter(ready);
        let best = chosen.or(default.filter(ready)).map(|d| d.id.clone());
        let pausing = best.is_none() && default.is_some();
        let change = best.filter(|id| !self.uses(id));
        let open = change.is_some() || (self.broke && !pausing);
        self.broke = false;
        if let Some(id) = change {
            let (n, last) = self.tried.entry(id).or_insert((0, now));
            *n += 1;
            *last = now;
        }
        (open, chosen.is_some())
    }
}

#[derive(Debug, Default)]
pub struct Watch {
    input: Side,
    output: Side,
    next: Option<Instant>,
    busy: bool,
}

impl Watch {
    pub fn event(&mut self, ev: &DeviceEvent, now: Instant) {
        match ev {
            DeviceEvent::InputOpened { id, .. } => self.input.event(Some(id), now),
            DeviceEvent::OutputOpened { id, .. } => self.output.event(Some(id), now),
            DeviceEvent::InputError(_) => self.input.event(None, now),
            DeviceEvent::OutputError(_) => self.output.event(None, now),
        }
        self.next = Some(now + SETTLE);
    }

    /// Whether to look at the devices now. If so, call `done` afterwards.
    pub fn due(&mut self, input: Option<&str>, output: Option<&str>, now: Instant) -> bool {
        let due = !self.busy
            && self.next.is_some_and(|t| now >= t)
            && (self.input.unsettled(input) || self.output.unsettled(output));
        self.busy |= due;
        due
    }

    /// What to open again, given what there is: for the microphone and for the headphones,
    /// whether it is the chosen device or Windows' default. None if there is nothing to do.
    pub fn plan(
        &mut self,
        list: &DeviceList,
        input: Option<&str>,
        output: Option<&str>,
        now: Instant,
    ) -> Option<(bool, bool)> {
        let (open_in, chosen_in) = self.input.plan(&list.inputs, list.default_input.as_ref(), input, now);
        let (open_out, chosen_out) = self.output.plan(&list.outputs, list.default_output.as_ref(), output, now);
        (open_in || open_out).then_some((chosen_in, chosen_out))
    }

    pub fn done(&mut self, now: Instant) {
        self.busy = false;
        self.next = Some(now + CHECK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PC whose microphones come and go, with the voice session's way of opening them.
    struct Pc {
        watch: Watch,
        wanted: Option<&'static str>,
        /// The first one is Windows' default.
        plugged: Vec<&'static str>,
        /// There, but doesn't open.
        stuck: Option<&'static str>,
        mic: Option<&'static str>,
        now: Instant,
        /// How often the devices were opened again.
        opened: u32,
    }

    impl Pc {
        fn new(wanted: Option<&'static str>, plugged: &[&'static str], stuck: Option<&'static str>) -> Self {
            let now = Instant::now();
            let mut pc = Self { watch: Watch::default(), wanted, plugged: plugged.to_vec(), stuck, mic: None, now, opened: 0 };
            pc.open(true);
            pc.opened = 0;
            pc
        }
        fn open(&mut self, chosen: bool) {
            self.opened += 1;
            let pick = self.wanted.filter(|w| chosen && self.plugged.contains(w)).or(self.plugged.first().copied());
            self.mic = pick.filter(|p| self.stuck != Some(*p));
            let ev = match self.mic {
                Some(m) => DeviceEvent::InputOpened { id: m.into(), name: m.into(), sample_rate: 48000 },
                None => DeviceEvent::InputError("no".into()),
            };
            self.watch.event(&ev, self.now);
            self.watch.event(&DeviceEvent::OutputOpened { id: "out".into(), name: "out".into(), sample_rate: 48000 }, self.now);
        }
        fn breaks(&mut self) {
            if self.mic.take().is_some() {
                self.watch.event(&DeviceEvent::InputError("gone".into()), self.now);
            }
        }
        fn plug(&mut self, devices: &[&'static str]) {
            let new_default = self.wanted.is_none() && self.plugged.first() != devices.first();
            self.plugged = devices.to_vec();
            if new_default || self.mic.is_some_and(|m| !devices.contains(&m)) {
                self.breaks();
            }
        }
        fn wait(&mut self, secs: u32) {
            for _ in 0..secs * 10 {
                self.now += Duration::from_millis(100);
                if self.watch.due(self.wanted, None, self.now) {
                    let dev = |n: &&'static str| AudioDevice { id: (*n).into(), name: (*n).into() };
                    let list = DeviceList {
                        inputs: self.plugged.iter().map(dev).collect(),
                        default_input: self.plugged.first().map(dev),
                        outputs: vec![dev(&"out")],
                        default_output: Some(dev(&"out")),
                    };
                    if let Some((chosen, _)) = self.watch.plan(&list, self.wanted, None, self.now) {
                        self.open(chosen);
                    }
                    self.watch.done(self.now);
                }
            }
        }
    }

    #[test]
    fn a_chosen_headset_comes_back() {
        let mut pc = Pc::new(Some("headset"), &["webcam", "headset"], None);
        pc.wait(60);
        assert_eq!((pc.mic, pc.opened), (Some("headset"), 0), "nothing happens while all is well");
        for round in 0..5 {
            pc.plug(&["webcam"]);
            pc.wait(2);
            assert_eq!((pc.mic, pc.opened), (Some("webcam"), 2 * round + 1), "unplugged: the default takes over");
            pc.wait(60);
            pc.plug(&["webcam", "headset"]);
            pc.wait(4);
            assert_eq!((pc.mic, pc.opened), (Some("headset"), 2 * round + 2), "plugged in again");
            pc.wait(60);
        }
    }

    #[test]
    fn the_only_headset_comes_back() {
        for wanted in [None, Some("headset")] {
            let mut pc = Pc::new(wanted, &["headset"], None);
            pc.wait(60);
            pc.plug(&[]);
            pc.wait(60);
            assert_eq!((pc.mic, pc.opened), (None, 1), "one try, then waiting");
            pc.plug(&["headset"]);
            pc.wait(4);
            assert_eq!((pc.mic, pc.opened), (Some("headset"), 2));
        }
    }

    #[test]
    fn follows_the_windows_default() {
        let mut pc = Pc::new(None, &["headset", "webcam"], None);
        pc.wait(60);
        pc.plug(&["webcam", "headset"]);
        pc.wait(2);
        assert_eq!((pc.mic, pc.opened), (Some("webcam"), 1));
        pc.wait(60);
        assert_eq!(pc.opened, 1);
        // Back and forth, faster than anyone would.
        for _ in 0..10 {
            pc.plug(&["headset", "webcam"]);
            pc.wait(2);
            pc.plug(&["webcam", "headset"]);
            pc.wait(2);
        }
        pc.wait(300);
        assert_eq!(pc.mic, Some("webcam"));
    }

    #[test]
    fn a_missing_device_is_picked_up_later() {
        let mut pc = Pc::new(Some("headset"), &[], None);
        pc.wait(60);
        assert_eq!((pc.mic, pc.opened), (None, 0));
        pc.plug(&["headset"]);
        pc.wait(4);
        assert_eq!((pc.mic, pc.opened), (Some("headset"), 1));
    }

    #[test]
    fn a_device_that_does_not_open_falls_back_to_the_default() {
        let mut pc = Pc::new(Some("headset"), &["webcam", "headset"], Some("headset"));
        pc.wait(600);
        assert_eq!(pc.mic, Some("webcam"));
        assert!(pc.opened <= 12, "in 10 minutes: {}", pc.opened);
        let before = pc.opened;
        pc.stuck = None;
        pc.plug(&["webcam"]);
        pc.wait(10);
        pc.plug(&["webcam", "headset"]);
        pc.wait(10);
        assert_eq!((pc.mic, pc.opened), (Some("headset"), before + 1), "a fresh start after it was away");
    }

    #[test]
    fn a_blocked_microphone_rarely_interrupts_the_headphones() {
        let mut pc = Pc::new(None, &["webcam"], Some("webcam"));
        pc.wait(600);
        assert_eq!(pc.mic, None);
        assert!(pc.opened <= 7, "in 10 minutes: {}", pc.opened);
    }

    #[test]
    fn a_loose_connection_is_tried_less_and_less() {
        for (wanted, plugged) in [(Some("headset"), vec!["webcam", "headset"]), (None, vec!["headset"])] {
            let mut pc = Pc::new(wanted, &plugged, None);
            for _ in 0..600 {
                if pc.mic == Some("headset") {
                    pc.breaks();
                }
                pc.wait(1);
            }
            assert!(pc.opened <= 14, "in 10 minutes: {}", pc.opened);
            pc.wait(600);
            assert_eq!(pc.mic, Some("headset"), "and it is used again once it holds");
        }
    }
}
