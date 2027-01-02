use rune::{AudioClip, AudioClipPlayer, AudioOutputState, Latest};
use std::f32::consts::TAU;

// A single soft pulse with a short attack and a smoothly tapered tail.
fn clip() -> AudioClip {
    const RATE: u32 = 48_000;
    let frames = RATE / 4;
    let mut samples = Vec::with_capacity(2 * frames as usize);
    for i in 0..frames {
        let t = i as f32 / RATE as f32;
        let phase = TAU * 740. * t;
        let envelope = (t / 0.012).min(1.) * (-16. * t).exp() * (1. - t * 4.);
        let sample = 0.16 * envelope * (phase.sin() + 0.14 * (2. * phase).sin());
        samples.extend([sample, sample]);
    }
    AudioClip::from_pcm_f32(RATE, 2, samples).unwrap()
}

#[derive(Default)]
pub(super) struct Chime {
    opening: Latest<Result<AudioClipPlayer, rune::AudioOutputError>>,
    player: Option<AudioClipPlayer>,
    last: Option<f64>,
    unavailable: bool,
    preview: bool,
}

impl Chime {
    pub fn setup(&self, wake: rune::Waker) {
        self.opening.set_waker(wake);
    }

    pub fn play(&mut self, now: f64, preview: bool, volume: u8) {
        if !preview && self.last.is_some_and(|last| now - last < 0.65) {
            return;
        }
        self.last = Some(now);
        self.preview = preview;
        if let Some(player) = &self.player {
            player.set_volume(f32::from(volume.min(100)) / 100.);
            player.seek_frame(0);
            player.play();
        } else if !self.opening.is_busy() {
            self.opening.request((), |_| AudioClipPlayer::open(clip()));
        }
    }

    // Let exactly one output own the notification sound. A failed device can be retried by previewing.
    pub fn system_sound(&mut self, enabled: bool, volume: u8, now: f64) -> bool {
        if !enabled || volume == 0 {
            return false;
        }
        if !self.unavailable {
            self.play(now, false, volume);
            return false;
        }
        volume == 100
    }
    pub fn poll(&mut self, enabled: bool, volume: u8, wake: &rune::Waker) -> Result<(), String> {
        if let Some(result) = self.opening.take() {
            self.unavailable = result.is_err();
            let player = result.map_err(|e| format!("无法播放提示音，{e}"))?;
            if self.preview || enabled {
                player.set_waker(wake.clone());
                player.set_volume(f32::from(volume.min(100)) / 100.);
                player.play();
                self.player = Some(player);
            }
        }
        if self
            .player
            .as_ref()
            .is_some_and(|p| p.state() == AudioOutputState::Ended || (!enabled && !self.preview))
        {
            self.player = None;
        }
        Ok(())
    }
}

#[test]
fn mute_and_burst_notifications_use_at_most_one_pulse() {
    let player = AudioClipPlayer::open_silent(clip()).unwrap();
    assert_eq!(player.total_frames(), 12000);
    let mut chime = Chime {
        player: Some(player),
        ..Default::default()
    };
    assert!(!chime.system_sound(false, 100, 0.));
    assert!(chime.last.is_none());
    chime.play(1., false, 100);
    chime.play(1.1, false, 100);
    assert_eq!(chime.last, Some(1.));
    chime.play(1.2, true, 25);
    assert_eq!(chime.player.as_ref().unwrap().volume(), 0.25);
    assert_eq!(chime.last, Some(1.2));
}
